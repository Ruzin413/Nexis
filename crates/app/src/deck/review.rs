//! The Review tab: comments, with their marks on the slide and a pane.

use std::sync::Arc;
use std::time::Duration;

use ed_editor::rich::author_color;
use ed_model::doc::Emu;
use ed_model::slides::{Clock, Comment, CommentAuthor, CommentId, Remark, ShapeId, SlideId};
use ed_render::{Color, Item, Point, Rect};
use ed_slides::comments_check::{self, Issue, IssueKind};
use ed_slides::{headers, px};
use ed_text::Shaper;
use ed_ui::actions::{SlideReviewCommand, SlideReviewPane, SlideReviewState};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme;
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, Focusable, FontWeight, KeyBinding, Stateful,
    Subscription, Task, Window, actions, div, prelude::*, px as gpx, rgb,
};

use crate::view::spell_dialogs::open_options;

use super::bar::button;
use super::{Geometry, Press, SlidesView, emu};

actions!(slide_review, [StopWriting]);

/// Half the size of a comment's mark, window pixels.
const MARK: f32 = 10.0;

pub fn key_bindings() -> Vec<KeyBinding> {
    ["SlideCard", "SlideCard > Prompt"]
        .map(|c| KeyBinding::new("escape", StopWriting, Some(c)))
        .into()
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    New,
    Reply(CommentId),
    Edit { thread: CommentId, id: CommentId },
}

struct Writing {
    what: What,
    prompt: Entity<Prompt>,
    _sent: Subscription,
}

pub struct Review {
    author: Arc<CommentAuthor>,
    pane: Option<SlideReviewPane>,
    /// The comment shown whole.
    chosen: Option<CommentId>,
    writing: Option<Writing>,
    issues: Vec<Issue>,
    /// The editor's count of changes the issues were found at.
    checked: Option<u64>,
    /// Waits for a pause before checking again.
    waiting: Option<Task<()>>,
    describing: Option<Describing>,
}

/// The box for the alternative text of a picture.
struct Describing {
    slide: SlideId,
    shape: ShapeId,
    prompt: Entity<Prompt>,
    _sent: Subscription,
}

/// After a change the slides are checked again when nothing more changed
/// for this long.
const PAUSE: Duration = Duration::from_millis(500);

impl Default for Review {
    fn default() -> Self {
        let name = std::env::var("USERNAME").unwrap_or_default();
        let name = if name.trim().is_empty() {
            "Author"
        } else {
            name.trim()
        };
        Review {
            author: Arc::new(CommentAuthor::new(name)),
            pane: None,
            chosen: None,
            writing: None,
            issues: Vec::new(),
            checked: None,
            waiting: None,
            describing: None,
        }
    }
}

impl Review {
    /// Another presentation came.
    pub fn reset(&mut self) {
        self.chosen = None;
        self.writing = None;
        self.issues.clear();
        self.checked = None;
        self.waiting = None;
        self.describing = None;
    }
}

/// What a kind of issue is called and why it matters; the same for all
/// issues shown together.
fn about(kind: &IssueKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        IssueKind::NoTitle => (
            "No slide title",
            "A screen reader and the slide list name slides by their titles.",
            "Add title",
        ),
        IssueKind::SameTitle(_) => (
            "Same title as another slide",
            "Different titles tell slides apart.",
            "Add a number",
        ),
        IssueKind::NoDescription => (
            "No alternative text",
            "Say in a few words what the picture shows, for those who cannot see it.",
            "Describe",
        ),
        IssueKind::LowContrast { .. } => (
            "Text is hard to read",
            "Its color is too close to what is behind it.",
            "Change color",
        ),
        IssueKind::ReadingOrder => (
            "Reading order",
            "A screen reader would jump back and forth on the slide.",
            "Put in order",
        ),
        IssueKind::NoHeaderRow => (
            "Table without a header row",
            "Headings tell what the cells below them mean.",
            "Use first row",
        ),
    }
}

/// The day and time of a remark, short: "Just now", "17:39", "22 Dec 17:39".
fn when(created: i64, now: Option<Clock>, ahead: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if created == 0 {
        return String::new();
    }
    let then = Clock::from_unix(created.div_euclid(1000) + ahead);
    let time = format!("{:02}:{:02}", then.hour, then.minute);
    let month = MONTHS[usize::from(then.month.clamp(1, 12)) - 1];
    match now {
        Some(n) if (0..60).contains(&(n.to_unix() - then.to_unix())) => "Just now".into(),
        Some(n) if (n.year, n.month, n.day) == (then.year, then.month, then.day) => time,
        Some(n) if n.year == then.year => format!("{} {month} {time}", then.day),
        _ => format!("{} {month} {}", then.day, then.year),
    }
}

/// A small word to click on.
fn act(id: impl Into<gpui::ElementId>, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_1()
        .rounded_sm()
        .text_size(gpx(12.))
        .text_color(rgb(theme::FOCUS))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .child(label)
}

impl SlidesView {
    pub(super) fn review_state(&self) -> SlideReviewState {
        SlideReviewState {
            pane: self.review.pane,
            spelling: self.spelling_open(),
            language: self.can_say_language(),
            comments: self.editor.has_comments(),
            chosen: self.chosen_comment().is_some(),
        }
    }

    /// The chosen comment, if it is still on the shown slide.
    fn chosen_comment(&self) -> Option<&Comment> {
        let id = self.review.chosen?;
        self.editor.comments().iter().find(|c| c.id() == id)
    }

    pub(super) fn review_command(
        &mut self,
        c: SlideReviewCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match c {
            SlideReviewCommand::NewComment if self.editor.current_slide().is_some() => {
                self.review.chosen = None;
                self.write_remark(What::New, "", w, cx);
            }
            SlideReviewCommand::NewComment => {}
            SlideReviewCommand::Spelling => self.check_spelling(w, cx),
            SlideReviewCommand::Proofing => open_options(0, w, cx),
            SlideReviewCommand::Thesaurus => self.open_thesaurus(w, cx),
            SlideReviewCommand::Compare => self.toggle_compare_pane(w, cx),
            SlideReviewCommand::Language => self.ask_language(w, cx),
            SlideReviewCommand::DeleteComment => {
                if let Some(id) = self.chosen_comment().map(Comment::id) {
                    let r = self.editor.delete_comment(id);
                    self.report(r, w, cx);
                }
            }
            SlideReviewCommand::GoToComment { back } => {
                let from = self.review.chosen;
                if let Some((slide, id)) = self.editor.next_comment(from, back) {
                    self.show_slide(slide, w, cx);
                    self.choose_comment(id, cx);
                }
            }
            SlideReviewCommand::Pane(p) => {
                let open = self.review.pane == Some(p);
                self.review.pane = (!open).then_some(p);
                self.review.writing = None;
                self.review.describing = None;
                self.changed(w, cx);
            }
        }
    }

    fn choose_comment(&mut self, id: CommentId, cx: &mut Context<Self>) {
        self.review.pane = Some(SlideReviewPane::Comments);
        if self.review.chosen != Some(id) {
            self.review.writing = None;
        }
        self.review.chosen = Some(id);
        cx.notify();
    }

    fn write_remark(&mut self, what: What, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        let hint = match what {
            What::New => "Start a comment",
            What::Reply(_) => "Reply",
            What::Edit { .. } => "Comment",
        };
        let prompt = cx.new(|cx| {
            let mut p = Prompt::new(hint, cx);
            p.set_text(text, cx);
            p
        });
        let sent = cx.subscribe_in(&prompt, w, |v: &mut Self, _, s: &Submitted, w, cx| {
            v.send_remark(&s.0, w, cx);
        });
        w.focus(&prompt.focus_handle(cx), cx);
        self.review.pane = Some(SlideReviewPane::Comments);
        self.review.writing = Some(Writing {
            what,
            prompt,
            _sent: sent,
        });
        cx.notify();
    }

    fn send_remark(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(writing) = self.review.writing.take() else {
            return;
        };
        let author = self.review.author.clone();
        let r = match writing.what {
            What::New => self.editor.add_comment(&author, text).map(|id| {
                self.review.chosen = id;
            }),
            What::Reply(id) => self.editor.answer_comment(id, &author, text),
            What::Edit { thread, id } => self.editor.rewrite_comment(thread, id, text),
        };
        w.focus(&self.focus, cx);
        self.report(r, w, cx);
    }

    fn stop_writing(&mut self, _: &StopWriting, w: &mut Window, cx: &mut Context<Self>) {
        self.review.writing = None;
        w.focus(&self.focus, cx);
        cx.notify();
    }

    // ---- Accessibility ----

    /// Keeps the list of issues up to date while it is shown: at once when it
    /// opens, later in a pause between changes.
    pub(super) fn recheck(&mut self, cx: &mut Context<Self>) {
        let now = self.editor.changes();
        if self.review.pane != Some(SlideReviewPane::Accessibility) {
            self.review.checked = None;
            return;
        }
        match self.review.checked {
            None => self.check_now(cx),
            Some(at) if at != now => {
                self.review.waiting = Some(cx.spawn(async move |v, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = v.update(cx, |v, cx| v.check_now(cx));
                }));
            }
            Some(_) => {}
        }
    }

    fn check_now(&mut self, cx: &mut Context<Self>) {
        self.review.waiting = None;
        self.review.checked = Some(self.editor.changes());
        self.review.issues = comments_check::check(self.editor.presentation());
        cx.notify();
    }

    fn fix_issue(&mut self, issue: &Issue, w: &mut Window, cx: &mut Context<Self>) {
        self.review.describing = None;
        if let (IssueKind::NoDescription, Some(shape)) = (&issue.kind, issue.shape) {
            self.editor.show_issue(issue);
            let prompt = cx.new(|cx| Prompt::new("What does it show?", cx));
            let sent = cx.subscribe_in(&prompt, w, |v: &mut Self, _, s: &Submitted, w, cx| {
                v.review.describing = None;
                let r = v.editor.describe(&s.0);
                w.focus(&v.focus, cx);
                v.report(r, w, cx);
                v.check_now(cx);
            });
            self.changed(w, cx);
            w.focus(&prompt.focus_handle(cx), cx);
            self.review.describing = Some(Describing {
                slide: issue.slide,
                shape,
                prompt,
                _sent: sent,
            });
            return;
        }
        let r = self.editor.fix_issue(issue);
        w.focus(&self.focus, cx);
        self.report(r, w, cx);
        self.check_now(cx);
    }

    fn render_issue(&self, i: usize, issue: &Issue, cx: &mut Context<Self>) -> Div {
        let pres = self.editor.presentation();
        let number = pres.slide_index(issue.slide).map_or(0, |n| n + 1);
        let shape = issue
            .shape
            .and_then(|id| pres.slide(issue.slide)?.find_shape(id));
        let name = match (shape, &issue.kind) {
            (Some(s), _) if !s.name.is_empty() => format!("Slide {number}: {}", s.name),
            _ => format!("Slide {number}"),
        };
        let swatch = match &issue.kind {
            IssueKind::LowContrast { text, back, .. } => Some(
                div()
                    .flex_none()
                    .px_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(*back))
                    .text_color(rgb(*text))
                    .child("Aa"),
            ),
            _ => None,
        };
        let describing = self.review.describing.as_ref();
        let describing = describing
            .filter(|d| d.slide == issue.slide && Some(d.shape) == issue.shape)
            .filter(|_| issue.kind == IssueKind::NoDescription);
        let (show, fix) = (issue.clone(), issue.clone());
        let row = div()
            .id(("issue", i))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |v, _, w, cx| {
                v.editor.show_issue(&show);
                v.changed(w, cx);
            }))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(swatch)
            .child(
                button(("fix-issue", i), about(&issue.kind).2, false).on_click(cx.listener(
                    move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.fix_issue(&fix, w, cx);
                    },
                )),
            );
        let writing = describing.map(|d| {
            let prompt = d.prompt.clone();
            div()
                .key_context("SlideCard")
                .on_action(cx.listener(|v, _: &StopWriting, w, cx| {
                    v.review.describing = None;
                    w.focus(&v.focus, cx);
                    cx.notify();
                }))
                .px_2()
                .pb_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .border_1()
                        .border_color(rgb(theme::FOCUS))
                        .rounded_sm()
                        .bg(rgb(theme::SURFACE))
                        .child(prompt.clone()),
                )
                .child(
                    div().flex().child(
                        act("describe-send", "Save")
                            .on_click(move |_, _, cx| prompt.update(cx, |p, cx| p.submit(cx))),
                    ),
                )
        });
        div().flex().flex_col().child(row).children(writing)
    }

    fn render_accessibility(&self, cx: &mut Context<Self>) -> Div {
        let issues = &self.review.issues;
        let mut groups: Vec<(&IssueKind, Vec<(usize, &Issue)>)> = Vec::new();
        for (i, issue) in issues.iter().enumerate() {
            let same =
                |k: &IssueKind| std::mem::discriminant(k) == std::mem::discriminant(&issue.kind);
            match groups.iter_mut().find(|(k, _)| same(k)) {
                Some((_, list)) => list.push((i, issue)),
                None => groups.push((&issue.kind, vec![(i, issue)])),
            }
        }
        let muted = |text: &'static str| {
            div()
                .text_size(gpx(12.))
                .text_color(rgb(theme::MUTED))
                .child(text)
        };
        let groups: Vec<Div> = groups
            .into_iter()
            .map(|(kind, list)| {
                let (title, why, _) = about(kind);
                let rows: Vec<Div> = list
                    .iter()
                    .map(|(i, issue)| self.render_issue(*i, issue, cx))
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{title} ({})", list.len())),
                    )
                    .child(muted(why))
                    .children(rows)
            })
            .collect();
        let none = groups
            .is_empty()
            .then(|| muted("Nothing found: everybody should be able to follow these slides."));
        let list = div()
            .id("issues")
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_h_0()
            .px_3()
            .pb_3()
            .overflow_y_scroll()
            .children(none)
            .children(groups);
        div().flex().flex_col().flex_1().min_h_0().child(list)
    }

    // ---- On the slide ----

    /// The middle of a comment's mark in the element, kept on the slide.
    fn mark_middle(g: &Geometry, at: (Emu, Emu)) -> Point {
        let p = g.to_element().point(Point::new(px(at.0), px(at.1)));
        let s = g.slide;
        Point::new(
            p.x.clamp(s.x + MARK, (s.x + s.w - MARK).max(s.x + MARK)),
            p.y.clamp(s.y + MARK, (s.y + s.h - MARK).max(s.y + MARK)),
        )
    }

    pub(super) fn comment_marks(&self, g: &Geometry, items: &mut Vec<Item>) {
        let moving = match &self.press {
            Some(Press::Comment { id, dx, dy, .. }) => Some((*id, *dx, *dy)),
            _ => None,
        };
        for c in self.editor.comments() {
            let chosen = self.review.chosen == Some(c.id());
            // Settled ones are shown only while they are read.
            if c.resolved && !chosen {
                continue;
            }
            let mut m = Self::mark_middle(g, c.at);
            if let Some((id, dx, dy)) = moving
                && id == c.id()
            {
                m = Point::new(m.x + dx, m.y + dy);
            }
            let color = author_color(&c.first.author.name);
            let color = Color(color << 8 | if c.resolved { 0x80 } else { 0xFF });
            let dot =
                |r: f32| ed_slides::geom::ellipse(Rect::new(m.x - r, m.y - r, 2.0 * r, 2.0 * r));
            let ring = if chosen { 3.0 } else { 1.5 };
            items.push(Item::Path {
                cmds: dot(MARK + ring),
                color: Color(if chosen { 0x333333FF } else { 0xFFFFFFFF }),
                stroke: None,
            });
            items.push(Item::Path {
                cmds: dot(MARK),
                color,
                stroke: None,
            });
            let label = c.first.author.initials.clone();
            let shaped = self.editor.shaper().shape(&label, 10.0);
            if shaped.width <= 2.0 * MARK {
                items.push(Item::Glyphs {
                    origin: Point::new(m.x - shaped.width / 2.0, m.y + 3.5),
                    size: 10.0,
                    color: Color(0xFFFFFFFF),
                    glyphs: shaped.glyphs,
                });
            }
        }
    }

    /// The comment whose mark is at `p` in the element; the last drawn is on
    /// top.
    pub(super) fn mark_at(&self, g: &Geometry, p: Point) -> Option<CommentId> {
        let hit = |c: &&Comment| {
            let m = Self::mark_middle(g, c.at);
            let shown = !c.resolved || self.review.chosen == Some(c.id());
            shown && (m.x - p.x).hypot(m.y - p.y) <= MARK + 2.0
        };
        self.editor
            .comments()
            .iter()
            .rev()
            .find(hit)
            .map(Comment::id)
    }

    /// The button came up over a mark: it was clicked, or dragged by this
    /// many window pixels.
    pub(super) fn mark_released(
        &mut self,
        id: CommentId,
        (dx, dy): (f32, f32),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_comment(id, cx);
        let (Some(g), Some(c)) = (self.geometry, self.chosen_comment()) else {
            return;
        };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let (width, height) = self.editor.slide_size();
        let to = |at: Emu, d: f32, max: f32| emu((px(at) + d / g.scale).clamp(0.0, max));
        let at = (to(c.at.0, dx, width), to(c.at.1, dy, height));
        let r = self.editor.move_comment(id, at);
        self.report(r, w, cx);
    }

    // ---- The pane ----

    fn writing_box(&self, w: &Writing, cx: &mut Context<Self>) -> Div {
        let label = match w.what {
            What::New => "Comment",
            What::Reply(_) => "Reply",
            What::Edit { .. } => "Save",
        };
        let prompt = w.prompt.clone();
        let send = act("card-send", label)
            .on_click(move |_, _, cx| prompt.update(cx, |p, cx| p.submit(cx)));
        let cancel = act("card-cancel", "Cancel")
            .on_click(cx.listener(|v, _, w, cx| v.stop_writing(&StopWriting, w, cx)));
        div()
            .key_context("SlideCard")
            .on_action(cx.listener(Self::stop_writing))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
                    .rounded_sm()
                    .bg(rgb(theme::SURFACE))
                    .child(w.prompt.clone()),
            )
            .child(div().flex().gap_1().child(send).child(cancel))
    }

    fn name_line(&self, author: &CommentAuthor, date: String) -> Div {
        let name = match author.name.as_str() {
            "" => "Unknown".to_string(),
            name => name.to_string(),
        };
        let badge = div()
            .flex_none()
            .size(gpx(20.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(author_color(&author.name)))
            .text_color(rgb(0xFFFFFF))
            .text_size(gpx(10.))
            .child(author.initials.chars().take(2).collect::<String>());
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
            .child(
                div()
                    .flex_none()
                    .text_size(gpx(11.))
                    .text_color(rgb(theme::MUTED))
                    .child(date),
            )
    }

    fn render_remark(
        &self,
        thread: CommentId,
        r: &Remark,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = r.id;
        let key = id.0 as u64;
        let writing = self.review.writing.as_ref();
        let edited = writing.filter(|w| w.what == What::Edit { thread, id });
        let body = match edited {
            Some(w) => self.writing_box(w, cx),
            None => div().child(r.text.clone()),
        };
        let text = r.text.clone();
        let acts = (open && writing.is_none()).then(|| {
            let edit =
                act(("edit-remark", key), "Edit").on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.write_remark(What::Edit { thread, id }, &text, w, cx);
                }));
            let delete =
                act(("delete-remark", key), "Delete").on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    let r = v.editor.delete_comment(id);
                    v.report(r, w, cx);
                }));
            div().flex().gap_1().child(edit).child(delete)
        });
        let date = when(r.created, headers::now(), headers::local_offset());
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(self.name_line(&r.author, date))
            .child(body)
            .children(acts)
    }

    fn render_comment(&self, c: &Comment, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id();
        let open = self.review.chosen == Some(id);
        let writing = self.review.writing.as_ref();
        let resolved = c.resolved.then(|| {
            div()
                .text_size(gpx(11.))
                .text_color(rgb(theme::GOOD))
                .child("Resolved")
        });
        let replies = c.replies.iter().filter(|_| open);
        let replies: Vec<Div> = replies
            .map(|r| self.render_remark(id, r, open, cx).pl_3())
            .collect();
        let more = (!open && !c.replies.is_empty()).then(|| {
            let n = c.replies.len();
            let text = if n == 1 {
                "1 reply".to_string()
            } else {
                format!("{n} replies")
            };
            div()
                .text_size(gpx(11.))
                .text_color(rgb(theme::MUTED))
                .child(text)
        });
        let foot = open.then(|| match writing {
            Some(w) if w.what == What::Reply(id) => self.writing_box(w, cx),
            Some(_) => div(),
            None => {
                let to = !c.resolved;
                let reply =
                    act("comment-reply", "Reply").on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.write_remark(What::Reply(id), "", w, cx);
                    }));
                let label = if to { "Resolve" } else { "Reopen" };
                let resolve =
                    act("comment-resolve", label).on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        let r = v.editor.resolve_comment(id, to);
                        v.report(r, w, cx);
                    }));
                div().flex().gap_1().child(reply).child(resolve)
            }
        });
        div()
            .id(("comment", id.0 as u64))
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(match open {
                true => author_color(&c.first.author.name),
                false => theme::BORDER,
            }))
            .bg(rgb(theme::SURFACE))
            .when(c.resolved && !open, |d| d.opacity(0.65))
            .when(!open, |d| d.cursor_pointer())
            .on_click(cx.listener(move |v, _, _, cx| v.choose_comment(id, cx)))
            .child(self.render_remark(id, &c.first, open, cx))
            .children(replies)
            .children(more)
            .children(resolved)
            .children(foot)
            .into_any_element()
    }

    fn render_comments(&self, cx: &mut Context<Self>) -> Div {
        let comments = self.editor.comments();
        let mut cards: Vec<AnyElement> = Vec::new();
        if let Some(w) = self.review.writing.as_ref().filter(|w| w.what == What::New) {
            cards.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
                    .bg(rgb(theme::SURFACE))
                    .child(self.name_line(&self.review.author, String::new()))
                    .child(self.writing_box(w, cx))
                    .into_any_element(),
            );
        }
        // Open ones first, each group as it was written.
        for resolved in [false, true] {
            let these = comments.iter().filter(|c| c.resolved == resolved);
            cards.extend(
                these
                    .map(|c| self.render_comment(c, cx))
                    .collect::<Vec<_>>(),
            );
        }
        let none = cards.is_empty().then(|| {
            let text = match self.editor.has_comments() {
                true => "This slide has no comments. Next shows the ones on other slides.",
                false => "There are no comments yet.",
            };
            div().text_color(rgb(theme::MUTED)).child(text)
        });
        let new = button("pane-new-comment", "New comment", false).on_click(
            cx.listener(|v, _, w, cx| v.review_command(SlideReviewCommand::NewComment, w, cx)),
        );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(div().flex().px_3().pb_2().child(new))
            .child(
                div()
                    .id("comment-list")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_3()
                    .overflow_y_scroll()
                    .children(none)
                    .children(cards),
            )
    }

    /// The pane beside the slide.
    pub(super) fn render_review(&self, cx: &mut Context<Self>) -> Option<Div> {
        let pane = self.review.pane?;
        if self.sorter.is_some() {
            return None;
        }
        let (title, body) = match pane {
            SlideReviewPane::Comments => ("Comments", self.render_comments(cx)),
            SlideReviewPane::Accessibility => ("Accessibility", self.render_accessibility(cx)),
        };
        let close =
            button("review-close", "\u{d7}", false).on_click(cx.listener(move |v, _, w, cx| {
                v.review_command(SlideReviewCommand::Pane(pane), w, cx)
            }));
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(gpx(290.))
                .h_full()
                .bg(rgb(theme::PANEL))
                .border_l_1()
                .border_color(rgb(theme::BORDER))
                .text_size(gpx(13.))
                .text_color(rgb(theme::TEXT))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(close),
                )
                .child(body),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remarks_say_when_they_were_written() {
        // 2026-12-22 12:09:35 UTC, in Nepal, 5 h 45 min ahead.
        let (at, ahead) = (1_797_941_375_531, 20_700);
        let clock = |later: i64| Some(Clock::from_unix(1_797_941_375 + ahead + later));
        assert_eq!(when(at, clock(5), ahead), "Just now");
        assert_eq!(when(at, clock(3600), ahead), "17:54");
        assert_eq!(when(at, clock(86_400), ahead), "22 Dec 17:54");
        assert_eq!(when(at, clock(40 * 86_400), ahead), "22 Dec 2026");
        assert_eq!(when(0, clock(0), ahead), "");
    }
}
