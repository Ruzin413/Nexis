//! What the View tab does: how the document is shown.

use ed_editor::Motion;
use ed_editor::rich::PageView;
use ed_ui::actions::{OutlineCommand, PageFit, TextView, ViewCommand};
use gpui::{Context, Div, InteractiveElement, KeyBinding, Window, actions};

use super::{CONTEXT, Doc, DocumentView, PAGE_GAP, SCROLLBAR_WIDTH};

actions!(
    document,
    [
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        ParagraphUp,
        ParagraphDown,
        SelectParagraphUp,
        SelectParagraphDown,
        DeleteWordBefore,
        DeleteWordAfter,
        SplitView,
        MoveParagraphUp,
        MoveParagraphDown,
    ]
);

pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("pageup", PageUp, c),
        KeyBinding::new("pagedown", PageDown, c),
        KeyBinding::new("shift-pageup", SelectPageUp, c),
        KeyBinding::new("shift-pagedown", SelectPageDown, c),
        KeyBinding::new("ctrl-up", ParagraphUp, c),
        KeyBinding::new("ctrl-down", ParagraphDown, c),
        KeyBinding::new("ctrl-shift-up", SelectParagraphUp, c),
        KeyBinding::new("ctrl-shift-down", SelectParagraphDown, c),
        KeyBinding::new("ctrl-backspace", DeleteWordBefore, c),
        KeyBinding::new("ctrl-delete", DeleteWordAfter, c),
        KeyBinding::new("ctrl-alt-s", SplitView, c),
        KeyBinding::new("alt-shift-up", MoveParagraphUp, c),
        KeyBinding::new("alt-shift-down", MoveParagraphDown, c),
    ]
}

pub(super) const MIN_ZOOM: f32 = 0.2;
pub(super) const MAX_ZOOM: f32 = 5.0;

/// Room for the cards of comments beside a page without edges.
const CARDS: f32 = 266.0;

pub(super) fn shown_as(view: PageView) -> TextView {
    match view {
        PageView::Print => TextView::Print,
        PageView::Web => TextView::Web,
        PageView::Draft => TextView::Draft,
        PageView::Read => TextView::Read,
        PageView::Outline => TextView::Outline,
    }
}

impl DocumentView {
    pub(super) fn on_view_keys(div: Div, cx: &mut Context<Self>) -> Div {
        div.on_action(cx.listener(|v, _: &PageUp, w, cx| v.step_view(false, false, w, cx)))
            .on_action(cx.listener(|v, _: &PageDown, w, cx| v.step_view(true, false, w, cx)))
            .on_action(cx.listener(|v, _: &SelectPageUp, w, cx| v.step_view(false, true, w, cx)))
            .on_action(cx.listener(|v, _: &SelectPageDown, w, cx| v.step_view(true, true, w, cx)))
            .on_action(cx.listener(|v, _: &ParagraphUp, w, cx| {
                v.step_paragraph(false, false, w, cx);
            }))
            .on_action(cx.listener(|v, _: &ParagraphDown, w, cx| {
                v.step_paragraph(true, false, w, cx);
            }))
            .on_action(cx.listener(|v, _: &SelectParagraphUp, w, cx| {
                v.step_paragraph(false, true, w, cx);
            }))
            .on_action(cx.listener(|v, _: &SelectParagraphDown, w, cx| {
                v.step_paragraph(true, true, w, cx);
            }))
            .on_action(cx.listener(|v, _: &DeleteWordBefore, w, cx| {
                v.word_edit(w, cx, |e| e.delete_word(false));
            }))
            .on_action(cx.listener(|v, _: &SplitView, _, cx| v.toggle_split(cx)))
            .on_action(cx.listener(|v, _: &MoveParagraphUp, w, cx| {
                v.outline_command(OutlineCommand::Move(false), w, cx);
            }))
            .on_action(cx.listener(|v, _: &MoveParagraphDown, w, cx| {
                v.outline_command(OutlineCommand::Move(true), w, cx);
            }))
            .on_action(cx.listener(|v, _: &DeleteWordAfter, w, cx| {
                v.word_edit(w, cx, |e| e.delete_word(true));
            }))
    }

    /// Whether the text is on sheets of paper, with grey around them.
    pub(super) fn on_paper(&self) -> bool {
        self.word().is_none_or(|e| e.page_view() == PageView::Print)
    }

    /// Whether the document is only read, screen by screen.
    pub(super) fn reads(&self) -> bool {
        self.word().is_some_and(|e| e.page_view() == PageView::Read)
    }

    /// Width for the text where it goes by the window.
    pub(super) fn view_room(&self) -> f32 {
        let cards = if self.notes.shown { CARDS } else { 0.0 };
        self.viewport.0 - SCROLLBAR_WIDTH - cards
    }

    pub(super) fn show_as(&mut self, view: TextView, cx: &mut Context<Self>) {
        if view == TextView::Read {
            self.split = None;
        }
        self.end_spread();
        let width = self.view_room() / self.zoom;
        let Some(e) = self.word_mut() else { return };
        e.set_view_width(width);
        e.set_page_view(match view {
            TextView::Print => PageView::Print,
            TextView::Web => PageView::Web,
            TextView::Draft => PageView::Draft,
            TextView::Read => PageView::Read,
            TextView::Outline => PageView::Outline,
        });
        self.pan = 0.0;
        cx.notify();
    }

    /// A key that moves the caret turns the screen where there is only
    /// reading. `false` elsewhere.
    pub(super) fn turn_by_key(&mut self, m: Motion, cx: &mut Context<Self>) -> bool {
        if !self.reads() {
            return false;
        }
        let forward = match m {
            Motion::Right | Motion::Down => true,
            Motion::Left | Motion::Up => false,
            _ => {
                let to_end = matches!(m, Motion::DocEnd | Motion::LineEnd);
                if let Some(e) = self.word_mut() {
                    let all = e.content_height() as f32;
                    e.scroll_by(if to_end { all } else { -all });
                }
                cx.notify();
                return true;
            }
        };
        if let Some(e) = self.word_mut() {
            e.turn_page(forward);
        }
        cx.notify();
        true
    }

    fn outline_command(
        &mut self,
        command: OutlineCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use OutlineCommand as O;
        self.word_edit(window, cx, |e| match command {
            O::Level(level) => {
                e.set_outline_level(level);
            }
            O::Shift(deeper) => {
                e.shift_outline(deeper);
            }
            O::Move(down) => {
                e.move_paragraphs(down);
            }
            O::Fold(fold) => e.fold_outline(fold),
            O::Show(most) => e.show_outline_levels(most),
        });
    }

    /// Page Up and Page Down.
    fn step_view(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let turn = if down { Motion::Down } else { Motion::Up };
        if self.turn_by_key(turn, cx) {
            return;
        }
        if let Some(e) = self.word_mut() {
            e.move_by_view(down, extend);
        }
        self.selection_changed(window, cx);
    }

    fn step_paragraph(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let turn = if down { Motion::Down } else { Motion::Up };
        if self.turn_by_key(turn, cx) {
            return;
        }
        if let Some(e) = self.word_mut() {
            e.move_by_paragraph(down, extend);
        }
        self.selection_changed(window, cx);
    }

    pub(super) fn view_command(
        &mut self,
        command: ViewCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            ViewCommand::Zoom(percent) => self.set_zoom(f32::from(percent) / 100.0, None, cx),
            ViewCommand::Fit(fit) => self.fit_page(fit, cx),
            ViewCommand::Navigation => self.toggle_navigation(cx),
            ViewCommand::Grid => {
                if let Some(e) = self.word_mut() {
                    e.show_grid(!e.grid_shown());
                }
                cx.notify();
            }
            ViewCommand::Ruler => self.toggle_ruler(cx),
            ViewCommand::Outline(command) => self.outline_command(command, window, cx),
            ViewCommand::Split => self.toggle_split(cx),
            ViewCommand::Show(view) => self.show_as(view, cx),
        }
    }

    /// Shows the caret's page as large as the window has room for.
    fn fit_page(&mut self, fit: PageFit, cx: &mut Context<Self>) {
        self.show_as(TextView::Print, cx);
        if fit == PageFit::Several {
            return self.show_spread(cx);
        }
        let free = self.bounds.size.width.as_f32() - SCROLLBAR_WIDTH - 2.0 * PAGE_GAP;
        let height = self.viewport.1;
        let Some(e) = self.word_mut() else { return };
        let page = e.page_info().0 - 1;
        let Some(page) = e.page_list().get(page).copied() else {
            return;
        };
        let wide = free / page.width;
        let zoom = match fit {
            PageFit::Width | PageFit::Several => wide,
            PageFit::Page => wide.min(height / (page.height + 2.0 * PAGE_GAP)),
        };
        self.set_zoom(zoom, None, cx);
        if fit == PageFit::Page
            && let Some(e) = self.word_mut()
        {
            let top = page.y - f64::from(PAGE_GAP) - e.scroll_offset();
            e.scroll_by(top as f32);
        }
        self.pan = 0.0;
        cx.notify();
    }

    /// Shows the page at `zoom` times its size; the text at `y` below the
    /// top of the view, or else its top, stays where it is.
    pub(super) fn set_zoom(&mut self, zoom: f32, y: Option<f32>, cx: &mut Context<Self>) {
        let new = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let (old, height) = (self.zoom, self.viewport.1);
        if let Doc::Word(e) = &mut self.doc
            && new != old
        {
            let y = y.unwrap_or(0.0);
            self.zoom = new;
            if self.spread.is_some() {
                self.follow = true;
                return cx.notify();
            }
            e.set_viewport(height / new);
            e.scroll_by(y / old - y / new);
            cx.notify();
        }
    }
}
