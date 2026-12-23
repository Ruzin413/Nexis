//! Writing in the shapes over the cells.

use std::rc::Rc;

use ed_editor::Motion;
use ed_model::sheet::DrawingKind;
use ed_model::slides::{BodyProps, Shape, ShapeId, ShapeKind, TextAnchor, TextBody, TextLoc};
use ed_model::slides::{SlideError, SlideParaFormat, Transform};
use ed_render::{DisplayList, Point as At};
use gpui::{Bounds, ClipboardItem, Context, MouseDownEvent, Pixels, Point, point, px, size};

use crate::nav::Dir;
use crate::objects::{MediaMap, Stage, ink, kind_of, on_side, stage, staged};
use crate::objects_view::Known;
use crate::view::{Drag, SheetView};

/// The shape that is written in, on a stage of its own until it is done.
pub(crate) struct Typing {
    index: usize,
    pub stage: Stage,
    known: Rc<Known>,
}

/// Keys that mean something else in a shape than in the cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Key {
    Arrow { dir: Dir, ctrl: bool, extend: bool },
    Line { end: bool, extend: bool },
    Doc { end: bool },
    Enter { shift: bool },
    Tab { back: bool },
    Delete,
    Backspace,
    Escape,
    All,
    Undo,
    Redo,
}

/// Selects the paragraph the caret is in: three clicks do.
pub fn select_paragraph<S: ed_text::Shaper>(stage: &mut ed_slides::SlideEditor<S>) {
    let head = |stage: &ed_slides::SlideEditor<S>| stage.text_selection().map(|(_, h)| h);
    let Some(from) = head(stage) else { return };
    // Line by line, for a paragraph may have many.
    while let Some(at) = head(stage) {
        stage.move_caret(Motion::LineStart, false);
        let start = head(stage);
        if start.is_none_or(|s| s.offset == 0) {
            break;
        }
        stage.move_caret(Motion::Left, false);
        if head(stage) == Some(at) {
            break;
        }
    }
    while let Some(at) = head(stage) {
        stage.move_caret(Motion::LineEnd, true);
        let end = head(stage);
        stage.move_caret(Motion::Right, true);
        let next = head(stage);
        if next.is_none_or(|n| n.para != from.para) {
            stage.move_caret(Motion::Left, true);
            break;
        }
        if next == end || next == Some(at) {
            break;
        }
    }
}

impl Typing {
    fn slide_loc(&self, shape: ShapeId) -> Option<TextLoc> {
        Some(TextLoc::shape(self.stage.current_slide()?, shape))
    }

    /// The caret goes to `p`, in pixels at 100% from the corner of the
    /// object.
    fn click(&mut self, p: At, extend: bool, clicks: usize) {
        let Some(loc) = self.stage.editing_text().or_else(|| self.text_at(p)) else {
            return;
        };
        let scene = self.stage.scene(0);
        let shape = scene.as_ref().and_then(|s| s.shape(loc.shape));
        let turn = shape.and_then(|s| s.text_affine().invert());
        let p = turn.map_or(p, |t| t.apply(p));
        match clicks {
            0 | 1 => self.stage.click_text(loc, p, extend),
            2 => self.stage.select_word_at(loc, p),
            _ => {
                self.stage.click_text(loc, p, false);
                select_paragraph(&mut self.stage);
            }
        }
    }

    /// The text at `p`: that of the shape, or of the one in the group there.
    fn text_at(&mut self, p: At) -> Option<TextLoc> {
        let scene = self.stage.scene(0)?;
        let whole = scene.shapes.first()?;
        let id = match whole.kind {
            ed_slides::BoxKind::Group => scene.inside_at(whole.id, p, 0.0)?.id,
            _ => whole.id,
        };
        let loc = self.slide_loc(id)?;
        self.stage.presentation().text(loc).is_some().then_some(loc)
    }

    /// Writes at the end of the text.
    fn go_to_end(&mut self) {
        let first = staged(&self.stage).first().map(|s| s.id);
        if let Some(loc) = first.and_then(|id| self.slide_loc(id)) {
            self.stage.edit_text_at(loc.at(usize::MAX, usize::MAX));
        }
    }
}

/// In the middle, as in a new shape.
fn empty_text() -> TextBody {
    let mut body = TextBody {
        props: BodyProps {
            anchor: Some(TextAnchor::Middle),
            ..BodyProps::default()
        },
        ..TextBody::default()
    };
    body.paragraphs[0].format = SlideParaFormat {
        align: Some(ed_model::doc::Align::Center),
        ..SlideParaFormat::default()
    };
    body
}

fn with_text(shape: &mut Shape) {
    shape.visit_mut(&mut |s| {
        if let ShapeKind::Auto(a) = &mut s.kind
            && !a.connector
            && a.text.is_none()
        {
            a.text = Some(empty_text());
        }
    });
}

impl SheetView {
    pub(crate) fn is_typing_in(&self, index: usize) -> bool {
        let typing = self.drawings.objects.typing.as_ref();
        typing.is_some_and(|t| t.index == index)
    }

    /// The text of a shape is being written.
    pub fn is_typing_in_shape(&self) -> bool {
        self.drawings.objects.typing.is_some()
    }

    /// Puts the caret in the text of a shape: at a point of the window, or
    /// at its end. False when it has none.
    pub(crate) fn start_typing(&mut self, index: usize, at: Option<Point<Pixels>>) -> bool {
        let (Some(known), Some(painter)) = (self.known(index), self.drawings.painter.clone())
        else {
            return false;
        };
        let grouped = known.shape.group.is_some();
        if !known.takes_text() && !grouped {
            return false;
        }
        let Some(anchor) = self.book.drawings(self.sheet).get(index).map(|d| d.anchor) else {
            return false;
        };
        let turn = known.shape.transform.unwrap_or_default();
        let (_, _, w, h) = self.box_of(self.base_of(&[index]), &anchor);
        let (width, height) = match on_side(turn.rotation) {
            true => (h, w),
            false => (w, h),
        };
        let mut shape = known.shape.clone();
        with_text(&mut shape);
        shape.transform = Some(Transform {
            x: 0,
            y: 0,
            width,
            height,
            ..turn
        });
        let theme = &self.book.object_theme();
        let (stage, _) = stage(painter, theme, vec![shape], (*known.media).clone());
        let mut typing = Typing {
            index,
            stage,
            known,
        };
        let placed = self.drawings.placed.iter().find(|p| p.index == index);
        match placed.zip(at) {
            Some((p, at)) => typing.click(p.local(at, self.zoom()), false, 1),
            None => typing.go_to_end(),
        }
        if typing.stage.editing_text().is_none() {
            return false;
        }
        self.choose(vec![index]);
        self.message = None;
        self.drawings.objects.typing = Some(typing);
        true
    }

    /// Ends the writing in a shape: what was written is one step to undo.
    pub(crate) fn end_typing(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.drawings.objects.typing.take() else {
            return;
        };
        cx.notify();
        if !t.stage.is_modified() {
            return;
        }
        let mut list = self.book.drawings(self.sheet).to_vec();
        let Some(d) = list.get_mut(t.index) else {
            return;
        };
        let Some(now) = staged(&t.stage).first() else {
            return;
        };
        let before = t.known.shape.transform.unwrap_or_default();
        let size = now.transform.unwrap_or_default();
        let shape = Shape {
            transform: Some(Transform {
                x: before.x,
                y: before.y,
                ..size
            }),
            ..now.clone()
        };
        let theme = &self.book.object_theme();
        let media: &MediaMap = &t.stage.presentation().media;
        match kind_of(&shape, Some(&d.kind), theme, media) {
            Ok(kind @ DrawingKind::Shape(_)) => {
                d.kind = kind;
                self.change_drawings("Typing", list, cx);
            }
            Ok(_) => {}
            Err(e) => self.message = Some(e),
        }
    }

    /// What the shape with the caret looks like.
    pub(crate) fn typed_face(&mut self, index: usize) -> Option<(Rc<DisplayList>, Rc<MediaMap>)> {
        let zoom = self.zoom();
        let t = self.drawings.objects.typing.as_mut()?;
        if t.index != index {
            return None;
        }
        let mut items = ink(&*t.stage.scene(0)?, zoom);
        items.extend(t.stage.text_overlay(zoom, At::new(0.0, 0.0), true));
        Some((Rc::new(DisplayList { items }), t.known.media.clone()))
    }

    /// A press inside the shape that is written in.
    pub(crate) fn press_text(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        match e.click_count {
            0 | 1 => self.caret_to(e.position, e.modifiers.shift, 1),
            clicks => self.caret_to(e.position, false, clicks),
        }
        if e.click_count < 2 {
            self.drag = Drag::Words;
        }
        cx.notify();
    }

    pub(crate) fn caret_to(&mut self, pos: Point<Pixels>, extend: bool, clicks: usize) {
        let zoom = self.zoom();
        let Some(t) = &mut self.drawings.objects.typing else {
            return;
        };
        let placed = self.drawings.placed.iter().find(|p| p.index == t.index);
        if let Some(p) = placed {
            t.click(p.local(pos, zoom), extend, clicks);
        }
    }

    /// Where a part of the text being written is in the window.
    pub(crate) fn typed_bounds(&mut self, range: std::ops::Range<usize>) -> Option<Bounds<Pixels>> {
        let zoom = self.zoom();
        let t = self.drawings.objects.typing.as_mut()?;
        let placed = self.drawings.placed.iter().find(|p| p.index == t.index)?;
        let b = t.stage.bounds_utf16(range)?;
        let at = placed.area.origin + point(px(b.x * zoom), px(b.y * zoom));
        Some(Bounds::new(at, size(px(b.w * zoom), px(b.h * zoom))))
    }

    /// The place in the text being written at a point of the window.
    pub(crate) fn typed_offset(&mut self, at: Point<Pixels>) -> Option<usize> {
        let zoom = self.zoom();
        let t = self.drawings.objects.typing.as_mut()?;
        let placed = self.drawings.placed.iter().find(|p| p.index == t.index)?;
        t.stage.offset_utf16_at(placed.local(at, zoom))
    }

    /// Runs an edit of the text being written.
    pub(crate) fn typed(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Stage) -> Result<(), SlideError>,
    ) {
        if let Some(t) = &mut self.drawings.objects.typing {
            self.message = f(&mut t.stage).err().map(|e| e.to_string());
        }
        cx.notify();
    }

    /// Text typed on the keyboard. False when it belongs in a cell.
    pub(crate) fn type_in_shape(&mut self) -> bool {
        if self.drawings.objects.typing.is_some() {
            return true;
        }
        match self.chosen()[..] {
            [one] if self.edit.is_none() => self.start_typing(one, None),
            _ => false,
        }
    }

    /// A key while an object is selected or written in. False when it does
    /// what it does in the cells.
    pub(crate) fn object_key(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        if self.edit.is_some() {
            return false;
        }
        if self.drawings.objects.typing.is_some() {
            return self.text_key(key, cx);
        }
        if self.drawings.objects.pen.is_some() && key == Key::Escape {
            self.drawings.objects.pen = None;
            cx.notify();
            return true;
        }
        let chosen = self.chosen();
        if chosen.is_empty() {
            return false;
        }
        match key {
            Key::Arrow { dir, ctrl, extend } => self.nudge(dir, ctrl, extend, cx),
            Key::Tab { back } => self.choose_next(back),
            Key::Enter { .. } => {
                if let [one] = chosen[..] {
                    self.start_typing(one, None);
                }
            }
            Key::All => {
                let list = self.book.drawings(self.sheet);
                let shown = |i: &usize| !list[*i].hidden && list[*i].kind != DrawingKind::Other;
                self.choose((0..list.len()).filter(shown).collect());
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn text_key(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        let Some(t) = &mut self.drawings.objects.typing else {
            return false;
        };
        let e = &mut t.stage;
        let mut done = Ok(());
        match key {
            Key::Arrow { dir, ctrl, extend } => {
                let motion = match (dir, ctrl) {
                    (Dir::Left, false) => Motion::Left,
                    (Dir::Left, true) => Motion::WordLeft,
                    (Dir::Right, false) => Motion::Right,
                    (Dir::Right, true) => Motion::WordRight,
                    (Dir::Up, _) => Motion::Up,
                    (Dir::Down, _) => Motion::Down,
                };
                e.move_caret(motion, extend);
            }
            Key::Line { end, extend } => {
                let motion = if end {
                    Motion::LineEnd
                } else {
                    Motion::LineStart
                };
                e.move_caret(motion, extend);
            }
            Key::Doc { end } => {
                let motion = if end {
                    Motion::DocEnd
                } else {
                    Motion::DocStart
                };
                e.move_caret(motion, false);
            }
            Key::Enter { shift: false } => done = e.newline(),
            Key::Enter { shift: true } => done = e.line_break(),
            Key::Tab { back } => done = e.tab(back),
            Key::Delete => done = e.delete_forward(),
            Key::Backspace => done = e.backspace(),
            Key::All => e.select_all_text(),
            Key::Escape => self.end_typing(cx),
            Key::Undo if e.can_undo() => drop(e.undo()),
            Key::Undo => {
                // Nothing was written: the step before is undone.
                self.end_typing(cx);
                return false;
            }
            Key::Redo => drop(e.redo()),
        }
        if let Err(e) = done {
            self.message = Some(e.to_string());
        }
        cx.notify();
        true
    }

    /// Copy and Cut in a shape that is written in. False when none is.
    pub(crate) fn copy_typed(&mut self, cut: bool, cx: &mut Context<Self>) -> bool {
        let Some(t) = &mut self.drawings.objects.typing else {
            return false;
        };
        let text = t.stage.selected_text();
        if !text.is_empty() {
            crate::clipboard::write(cx, ClipboardItem::new_string(text));
            if cut {
                self.typed(cx, |e| e.delete_text_selection("Cut"));
            }
        }
        cx.notify();
        true
    }
}
