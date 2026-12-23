//! The caret in an equation. While it is there the keys work on the
//! equation, and the selection of the text is the place behind it.

use std::collections::HashMap;
use std::sync::Arc;

use ed_math::{Align, Change, Kind, Look, Move, Place, Row, Step, Style, Table};
use ed_model::doc::{BlockId, CharFormat, CharProp, Color, Inline, Paragraph, Pos, RichText};
use ed_model::doc::{OBJECT, is_break, stands_alone};
use ed_model::doc_ops::DocOp;
use ed_render::{Item, Point, Rect};
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::equation::{EquationBox, LOOK, Read, color_in};
use super::objects::MARK;
use super::paint::{CURSOR, Layers, SELECTION};
use super::runs::ObjectKind;
use super::{CharState, Clip, DocEditor, Motion, Selection};

/// Undo merge key of typing in an equation.
const TYPING: u64 = 0x_E90A;
/// So far beside an equation a click still goes into it.
const NEAR: f32 = 5.0;
const EDGE: ed_render::Color = ed_render::Color(0xB9C4D2FF);

/// The equation that the caret is in.
pub(crate) struct Open {
    pub at: Pos,
    raw: Arc<str>,
    read: Read,
    editor: ed_math::Editor,
}

#[derive(Default)]
pub(crate) struct Editing {
    open: Option<Open>,
    /// Where the caret was in equations as they were, for undo.
    places: HashMap<Arc<str>, (Place, Option<Place>)>,
    /// How many bytes before the caret an input method is still changing.
    composing: usize,
    /// The equation that the last operation put into the text.
    put: Option<Pos>,
}

impl Editing {
    pub fn close(&mut self) {
        self.open = None;
        self.composing = 0;
    }

    /// Notes what undo and redo put back.
    pub fn note(&mut self, op: &DocOp) {
        if let DocOp::InsertText { at, text } = op
            && text.text.len() == MARK
            && text.objects.iter().any(|o| o.equation().is_some())
        {
            self.put = Some(*at);
        }
    }

    pub fn before_history(&mut self) {
        self.put = None;
    }

    fn remember(&mut self, raw: &Arc<str>, editor: &ed_math::Editor) {
        if self.places.len() > 2_000 {
            self.places.clear();
        }
        let place = (editor.caret.clone(), editor.anchor.clone());
        self.places.insert(raw.clone(), place);
    }
}

/// The equation that the caret is in, for the ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquationState {
    /// On a line of its own, not in a line of text.
    pub display: bool,
    /// Whether it could be on one.
    pub alone: bool,
    /// Where it stands on its own line.
    pub align: Align,
    pub empty: bool,
    pub selected: bool,
    /// The caret is in a matrix or in lines below each other.
    pub table: bool,
    pub bold: bool,
    pub italic: bool,
    /// The selection is words, not signs.
    pub words: bool,
}

fn behind(at: Pos) -> Pos {
    Pos::new(at.block, at.offset + MARK)
}

fn for_all(row: &Row, holds: &dyn Fn(Look) -> bool) -> bool {
    row.iter().all(|n| {
        let own = n.as_text().is_none_or(|t| holds(t.look));
        own && n.slots().into_iter().all(|r| for_all(r, holds))
    })
}

fn is_bold(look: Look) -> bool {
    matches!(look.style, Some(Style::Bold | Style::BoldItalic))
}

/// Letters lean unless something else is said.
fn is_italic(look: Look) -> bool {
    !look.words && matches!(look.style, None | Some(Style::Italic | Style::BoldItalic))
}

impl<S: Shaper> Core<S> {
    pub(crate) fn open_equation(&self) -> Option<&Open> {
        let open = self.equation.open.as_ref()?;
        let there = self.doc.object_at(open.at)?.equation()?;
        let here = self.sel.anchor == self.sel.head && self.sel.head == behind(open.at);
        (here && there.raw == open.raw).then_some(open)
    }

    /// Where the left end of the room of an equation is on its baseline.
    /// Absolute, where the flow is.
    fn equation_place(&mut self, at: Pos) -> Option<(f32, f64, Arc<EquationBox>)> {
        self.doc.object_at(at)?.equation()?;
        let (ox, oy) = self.origin(at.block);
        let text = self.para_text(at.block).to_string();
        let l = self.layouts.get(&at.block)?;
        let run = l.shaped.runs.iter().find(|r| r.text.start == at.offset)?;
        let Some(ObjectKind::Equation(shown)) = &l.paints.get(run.style)?.object else {
            return None;
        };
        let k = l.line_index(at.offset, false);
        let line = l.lines.get(k)?;
        let x = ox + l.line_x(&text, k, at.offset);
        Some((x, oy + f64::from(line.top + line.baseline), shown.clone()))
    }

    /// Paints an equation, and the caret or the selection in it.
    pub(crate) fn paint_equation(
        &self,
        shown: &EquationBox,
        at: Pos,
        origin: Point,
        (size, color): (f32, u32),
        active: bool,
        out: &mut Layers,
    ) {
        let items = shown.items(origin, size, color, self.printing);
        out.text.extend(items);
        if self.printing || !active {
            return;
        }
        let Some(open) = self.open_equation().filter(|o| o.at == at) else {
            return;
        };
        let left = origin.x + shown.left;
        let moved = |r: Rect| Rect::new(r.x + left, r.y + origin.y, r.w, r.h);
        let l = &shown.layout;
        let own = shown.own_width();
        let around = Rect::new(-3.0, -l.ascent - 3.0, own + 6.0, l.ascent + l.descent + 6.0);
        out.back.push(Item::Path {
            cmds: super::equation::frame(moved(around)),
            color: EDGE,
            stroke: Some(1.0),
        });
        if let Some((path, range)) = open.editor.selection() {
            let rects = l.selected(&path, range).into_iter();
            out.select.extend(rects.map(|r| Item::Rect {
                rect: moved(r),
                color: SELECTION,
            }));
        } else if self.show_cursor
            && let Some(caret) = l.caret(&open.editor.caret)
        {
            let rect = Rect {
                w: 1.0,
                ..moved(caret)
            };
            let color = CURSOR;
            out.front.push(Item::Rect { rect, color });
        }
    }
}

/// Copied text with what its equations say, for other programs.
pub(crate) fn told(clip: &mut Clip) {
    let marks = clip.text.matches(OBJECT).count();
    let objects = || clip.paragraphs.iter().flat_map(|p| &p.text.objects);
    if marks == 0 || objects().count() != marks || !objects().any(|o| o.equation().is_some()) {
        return;
    }
    let mut out = String::with_capacity(clip.text.len());
    let mut parts = clip.text.split(OBJECT);
    out.push_str(parts.next().unwrap_or_default());
    for (o, rest) in objects().zip(parts) {
        match o.equation() {
            Some(e) => out.push_str(&e.text),
            None => out.push(OBJECT),
        }
        out.push_str(rest);
    }
    clip.text = out;
}

impl<S: Shaper> DocEditor<S> {
    /// Whether the caret is in an equation.
    pub fn in_equation(&self) -> bool {
        self.core.open_equation().is_some()
    }

    pub fn equation_state(&self) -> Option<EquationState> {
        let open = self.core.open_equation()?;
        let e = &open.editor;
        let of = match e.selection() {
            Some(_) => e.selected(),
            None => open.read.row.clone(),
        };
        let some = !of.is_empty();
        let rows = (0..e.caret.path.len()).filter_map(|n| {
            let row = ed_math::row_at(&e.row, &e.caret.path[..n])?;
            row.get(e.caret.path[n].node)
        });
        Some(EquationState {
            display: open.read.display.is_some(),
            alone: stands_alone(self.core.para_text(open.at.block), open.at.offset),
            align: open.read.display.flatten().unwrap_or(Align::Center),
            empty: e.row.is_empty(),
            selected: e.selection().is_some(),
            table: rows
                .into_iter()
                .any(|n| matches!(n.kind, Kind::Matrix { .. } | Kind::Lines(_))),
            bold: some && for_all(&of, &is_bold),
            italic: some && for_all(&of, &is_italic),
            words: some && for_all(&of, &|l| l.words),
        })
    }

    /// Puts the caret into the equation at `at`.
    fn enter_equation(&mut self, at: Pos, place: impl FnOnce(&Row) -> Place) -> bool {
        self.core.equation.composing = 0;
        if !self.can_edit() {
            return false;
        }
        let Some(o) = self.core.doc.object_at(at).and_then(Inline::equation) else {
            return false;
        };
        let raw = o.raw.clone();
        let Some(read) = Read::new(&raw) else {
            return false;
        };
        let mut editor = ed_math::Editor::new(read.row.clone());
        editor.go(place(&editor.row), false);
        let p = behind(at);
        self.core.sel = Selection { anchor: p, head: p };
        self.after_move();
        self.core.equation.open = Some(Open {
            at,
            raw,
            read,
            editor,
        });
        true
    }

    /// Puts the caret into the text beside the equation it is in.
    pub(crate) fn leave_equation(&mut self, after: bool) {
        if let Some(open) = self.core.equation.open.take() {
            let p = if after { behind(open.at) } else { open.at };
            self.core.sel = Selection { anchor: p, head: p };
            self.after_move();
        }
    }

    /// Changes the equation that the caret is in, as one undo step or as
    /// part of the typing before it. False when it is in none.
    fn change_equation(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Read, &mut ed_math::Editor) -> Change,
    ) -> bool {
        if self.core.open_equation().is_none() {
            return false;
        }
        let Some(mut open) = self.core.equation.open.take() else {
            return false;
        };
        self.core.equation.remember(&open.raw, &open.editor);
        let was = (open.editor.clone(), open.read.display);
        let change = f(&mut open.read, &mut open.editor);
        if was == (open.editor.clone(), open.read.display) {
            self.core.equation.open = Some(open);
            return true;
        }
        let moved = was.0.row == open.editor.row && was.1 == open.read.display;
        if moved {
            self.history.end_merge();
            self.core.equation.open = Some(open);
            return true;
        }
        open.read.row = open.editor.row.clone();
        let shown = ed_math::to_linear(&open.read.row);
        let new = Inline::new_equation(shown, &open.read.markup());
        let raw = new.equation().map(|o| o.raw.clone());
        let ops = self.core.doc.replace_object(open.at, new);
        let (Some(raw), Ok(ops)) = (raw, ops) else {
            self.core.equation.open = Some(open);
            return true;
        };
        let merge = (change == Change::Typed && was.0.selection().is_none()).then_some(TYPING);
        if merge.is_none() {
            self.history.end_merge();
        }
        let done = self.run(label, merge, Plan::at(ops, behind(open.at)));
        if done.is_ok() {
            open.raw = raw;
            self.core.equation.remember(&open.raw, &open.editor);
        } else {
            open.editor = was.0;
            open.read.row = open.editor.row.clone();
            open.read.display = was.1;
        }
        self.core.equation.open = Some(open);
        true
    }

    // ---- What the commands of the text do in an equation: each returns
    // ---- whether the caret is in one.

    pub(crate) fn equation_type(&mut self, text: &str) -> bool {
        let composed = std::mem::take(&mut self.core.equation.composing);
        self.change_equation("Typing", |_, e| {
            if composed > 0 {
                e.compose(composed, "");
            }
            match e.type_text(text) {
                Change::None if composed > 0 => Change::Typed,
                change => change,
            }
        })
    }

    /// Letters that an input method may still change.
    pub(crate) fn equation_compose(&mut self, text: &str) -> bool {
        let before = self.core.equation.composing;
        let mut now = 0;
        let inside = self.change_equation("Typing", |_, e| {
            now = e.compose(before, text);
            Change::Typed
        });
        self.core.equation.composing = now;
        inside
    }

    pub(crate) fn equation_end_composition(&mut self) {
        self.core.equation.composing = 0;
    }

    /// The caret in the equation as [`Core::caret`] has it.
    pub(crate) fn equation_caret(&mut self) -> Option<(f32, f64, f32)> {
        let open = self.core.open_equation()?;
        let (at, place) = (open.at, open.editor.caret.clone());
        let (left, baseline, shown) = self.core.equation_place(at)?;
        let caret = shown.layout.caret(&place)?;
        let x = left + shown.left + caret.x;
        Some((x, baseline + f64::from(caret.y), caret.h))
    }

    pub(crate) fn equation_paste(&mut self, text: &str) -> bool {
        self.change_equation("Paste", |_, e| {
            e.paste(text);
            Change::Built
        })
    }

    pub(crate) fn equation_delete(&mut self, forward: bool) -> bool {
        let Some(open) = self.core.open_equation() else {
            return !forward && self.enter_behind();
        };
        if open.editor.row.is_empty() {
            self.delete_equation();
            return true;
        }
        self.change_equation("Delete", |_, e| match e.selection() {
            Some(_) => {
                e.delete(forward);
                Change::Built
            }
            None => e.delete(forward),
        })
    }

    /// Backspace behind an equation goes into it first.
    fn enter_behind(&mut self) -> bool {
        let Selection { anchor, head } = self.core.sel;
        let Some(at) = head.offset.checked_sub(MARK).filter(|_| anchor == head) else {
            return false;
        };
        self.enter_equation(Pos::new(head.block, at), |row| Place {
            path: Vec::new(),
            at: ed_math::length(row),
        })
    }

    /// Takes the equation out of the text.
    pub fn delete_equation(&mut self) -> bool {
        let Some(at) = self.core.open_equation().map(|o| o.at) else {
            return false;
        };
        self.core.equation.close();
        self.history.end_merge();
        let plan = self.core.deletion(at, behind(at), at);
        let _ = self.run("Delete equation", None, plan);
        true
    }

    pub(crate) fn equation_cut(&mut self) -> bool {
        self.change_equation("Cut", |_, e| {
            e.cut();
            Change::Built
        })
    }

    /// Enter: another line where there are lines. Otherwise the caret goes
    /// behind the equation, and the text does what it does there.
    pub(crate) fn equation_newline(&mut self) -> bool {
        if self.equation_state().is_some_and(|s| s.table) {
            return self.equation_line_break();
        }
        self.change_equation("Equation", |_, e| e.finish());
        self.leave_equation(true);
        false
    }

    pub(crate) fn equation_line_break(&mut self) -> bool {
        self.change_equation("New line", |_, e| {
            e.new_line();
            Change::Built
        })
    }

    pub(crate) fn equation_tab(&mut self, back: bool) -> bool {
        let to = if back { Move::Previous } else { Move::Next };
        self.change_equation("Equation", |_, e| {
            e.go_to(to, false);
            Change::None
        })
    }

    /// First all of the equation, then all of the text.
    pub(crate) fn equation_select_all(&mut self) -> bool {
        let Some(open) = self.core.open_equation() else {
            return false;
        };
        let all = |e: &ed_math::Editor| {
            let whole = (Vec::new(), 0..ed_math::length(&e.row));
            e.selection().is_some_and(|s| s == whole)
        };
        if open.editor.row.is_empty() || all(&open.editor) {
            self.leave_equation(true);
            return false;
        }
        self.change_equation("Equation", |_, e| {
            e.select_all();
            Change::None
        })
    }

    pub(crate) fn equation_has_selection(&self) -> Option<bool> {
        let open = self.core.open_equation()?;
        Some(open.editor.selection().is_some())
    }

    /// What is selected in an equation, for the clipboard.
    pub(crate) fn equation_copy(&self) -> Option<Option<Clip>> {
        let open = self.core.open_equation()?;
        let row = open.editor.selected();
        if row.is_empty() {
            return Some(None);
        }
        let shown = ed_math::to_linear(&row);
        let object = Inline::new_equation(shown.clone(), &ed_math::write(&row, &open.read.look));
        let mut text = RichText::default();
        text.push_object(object, CharFormat::default());
        Some(Some(Clip {
            text: shown,
            paragraphs: vec![Paragraph {
                text,
                ..Paragraph::default()
            }],
            blocks: None,
        }))
    }

    /// Moves in, into and out of equations.
    pub(crate) fn equation_move(&mut self, motion: Motion, extend: bool) -> bool {
        self.core.equation.composing = 0;
        let Some(open) = self.core.open_equation() else {
            self.core.equation.close();
            return !extend && self.enter_beside(motion);
        };
        let at = open.at;
        let to = match motion {
            Motion::Left | Motion::WordLeft => Move::Left,
            Motion::Right | Motion::WordRight => Move::Right,
            Motion::LineStart => Move::Start,
            Motion::LineEnd => Move::End,
            Motion::Up | Motion::Down => {
                let up = motion == Motion::Up;
                let shown = self.core.equation_place(at).map(|p| p.2);
                let mut went = false;
                self.change_equation("Equation", |_, e| {
                    went = shown.is_some_and(|s| e.go_vertically(&s.layout, up, extend));
                    Change::None
                });
                if !went && !extend {
                    self.leave_equation(!up);
                }
                return went || extend;
            }
            Motion::DocStart | Motion::DocEnd => {
                self.leave_equation(motion == Motion::DocEnd);
                return false;
            }
        };
        let mut went = false;
        self.change_equation("Equation", |_, e| {
            let was = e.caret.clone();
            went = e.go_to(to, extend);
            if matches!(to, Move::Start | Move::End) && e.caret == was {
                // From the end of a part to that of the whole.
                let at = if to == Move::End {
                    ed_math::length(&e.row)
                } else {
                    0
                };
                e.go(
                    Place {
                        path: Vec::new(),
                        at,
                    },
                    extend,
                );
                went = e.caret != was;
            }
            Change::None
        });
        if went {
            return true;
        }
        let after = matches!(to, Move::Right | Move::End);
        if extend {
            // The whole equation, as part of the text.
            self.core.equation.close();
            let (a, b) = (at, behind(at));
            let (anchor, head) = if after { (a, b) } else { (b, a) };
            self.core.sel = Selection { anchor, head };
            self.after_move();
            return true;
        }
        if after {
            self.change_equation("Equation", |_, e| e.finish());
        }
        self.leave_equation(after);
        matches!(to, Move::Left | Move::Right)
    }

    fn enter_beside(&mut self, motion: Motion) -> bool {
        let Selection { anchor, head } = self.core.sel;
        if anchor != head {
            return false;
        }
        match motion {
            Motion::Left => self.enter_behind(),
            Motion::Right => self.enter_equation(head, |_| Place::default()),
            _ => false,
        }
    }

    /// A click or a drag at a point, absolute, with the text's place there.
    pub(crate) fn equation_click(&mut self, x: f32, y: f64, hit: Pos, extend: bool) -> bool {
        let open = self.core.open_equation().map(|o| o.at);
        let (x, y) = self.core.to_text(x, y);
        let before = hit.offset.checked_sub(MARK);
        let near = [Some(hit.offset), before].into_iter().flatten();
        let under = near.map(|at| Pos::new(hit.block, at)).find_map(|at| {
            let (left, baseline, shown) = self.core.equation_place(at)?;
            let p = Point::new(x - left - shown.left, (y - baseline) as f32);
            let l = &shown.layout;
            let across = (-NEAR..=shown.own_width() + NEAR).contains(&p.x);
            let down = (-l.ascent - NEAR..=l.descent + NEAR).contains(&p.y);
            (across && down).then(|| (at, l.place_at(p)))
        });
        match (under, open) {
            (Some((at, place)), Some(open)) if at == open && extend => {
                self.change_equation("Equation", |_, e| {
                    e.go(place, true);
                    Change::None
                })
            }
            (Some((at, place)), _) if !extend => self.enter_equation(at, |_| place),
            (_, Some(open)) if extend => {
                // Out of the equation, which is selected as a whole.
                let from = if hit.block == open.block && hit.offset <= open.offset {
                    behind(open)
                } else {
                    open
                };
                self.core.equation.close();
                self.core.sel.anchor = from;
                false
            }
            _ => false,
        }
    }

    /// A double click selects the part of the equation around it.
    pub(crate) fn equation_double_click(&mut self, x: f32, y: f64, hit: Pos) -> bool {
        if !self.equation_click(x, y, hit, false) {
            return false;
        }
        self.change_equation("Equation", |_, e| {
            let path = e.caret.path.clone();
            let end = ed_math::row_at(&e.row, &path).map_or(0, ed_math::length);
            let start = Place {
                path: path.clone(),
                at: 0,
            };
            e.go(start, false);
            e.go(Place { path, at: end }, true);
            Change::None
        })
    }

    /// After undo and redo: the caret goes back to where it was in the
    /// equation that it is in, or that was changed.
    pub(crate) fn equation_after_history(&mut self) {
        let open = self.core.equation.open.take().map(|o| o.at);
        let put = self.core.equation.put.take();
        let Selection { anchor, head } = self.core.sel;
        let here = |at: &Pos| anchor == head && head == behind(*at);
        let known = |at: Pos| {
            let o = self.core.doc.object_at(at).and_then(Inline::equation)?;
            self.core.equation.places.get(&o.raw).cloned()
        };
        let (at, place) = match (open.filter(here), put.filter(here)) {
            (Some(at), _) => (at, known(at)),
            (_, Some(at)) if known(at).is_some() => (at, known(at)),
            _ => return,
        };
        self.enter_equation(at, |row| {
            let end = Place {
                path: Vec::<Step>::new(),
                at: ed_math::length(row),
            };
            place.map_or(end, |p| p.0)
        });
    }

    /// Bold and italic, and with something selected the colour, are for
    /// letters; the rest is for the equation as a whole. Returns whether the
    /// caret is in one.
    pub(crate) fn equation_format(&mut self, label: &str, props: &[CharProp]) -> bool {
        let Some(open) = self.core.open_equation() else {
            return false;
        };
        let (at, selected) = (open.at, open.editor.selection().is_some());
        let of = match selected {
            true => open.editor.selected(),
            false => open.editor.row.clone(),
        };
        let has = (for_all(&of, &is_bold), for_all(&of, &is_italic));
        for p in props {
            match p {
                CharProp::Bold(_) => self.equation_letters(label, |l| {
                    l.style = style_of(!has.0, is_italic(*l));
                }),
                CharProp::Italic(_) => self.equation_letters(label, |l| {
                    l.style = style_of(is_bold(*l), !has.1);
                }),
                CharProp::Color(c) if selected => {
                    let rgb = c.as_ref().filter(|c| **c != Color::Auto);
                    let rgb = rgb.map(|c| self.core.doc.color_rgb(c));
                    self.change_equation(label, |read, e| {
                        let look = colored(&read.look, rgb);
                        e.format(|f| *f = look.clone());
                        Change::Built
                    });
                }
                _ => {}
            }
        }
        let whole: Vec<CharProp> = props
            .iter()
            .filter(|p| match p {
                CharProp::Size(_) | CharProp::SizeCs(_) | CharProp::Highlight(_) => true,
                CharProp::Color(_) => !selected,
                _ => false,
            })
            .cloned()
            .collect();
        if !whole.is_empty() {
            let ops = self.core.char_ops(at, behind(at), &whole);
            self.keep_open(|e| {
                let _ = e.apply_ops(label, ops);
            });
        }
        true
    }

    /// Runs `f`, which changes the text but not the equation.
    fn keep_open(&mut self, f: impl FnOnce(&mut Self)) {
        let open = self.core.equation.open.take();
        if let Some(o) = &open {
            self.core.equation.remember(&o.raw, &o.editor);
        }
        f(self);
        self.core.equation.open = open;
    }

    fn equation_letters(&mut self, label: &str, change: impl Fn(&mut Look)) {
        self.change_equation(label, |_, e| {
            let was = (e.caret.clone(), e.anchor.clone());
            let whole = e.selection().is_none();
            if whole {
                e.select_all();
            }
            e.look(change);
            if whole {
                (e.caret, e.anchor) = was;
            }
            Change::Built
        });
    }

    /// The look of the equation that the caret is in, for the ribbon.
    pub(crate) fn equation_char_state(&self) -> Option<CharState> {
        let at = self.core.open_equation()?.at;
        let p = self.core.doc.paragraph(at.block)?;
        let format = p.text.format_at(at.offset)?;
        let format = self.core.doc.resolve_char(&p.format, format);
        let state = self.equation_state()?;
        Some(CharState {
            bold: state.bold,
            italic: state.italic,
            ..self.core.state_of(&[format])
        })
    }

    // ---- Commands of its own ----

    /// Puts an equation at the caret, or into the one that it is in. Without
    /// `row` it is made of the selected text, or is new and empty.
    pub fn insert_equation(&mut self, row: Option<Row>) -> bool {
        if self.in_equation() {
            return self.insert_in_equation(row.unwrap_or_default());
        }
        if !self.can_edit() {
            return false;
        }
        let (a, b) = self.core.ordered();
        if a.block != b.block {
            return false;
        }
        let row = row.unwrap_or_else(|| {
            let chosen = self.core.text_between(a, b);
            let has_objects = chosen.contains(ed_model::doc::OBJECT);
            match has_objects || chosen.contains(is_break) {
                true => Row::new(),
                false => ed_math::from_linear(chosen.trim()),
            }
        });
        let mut editor = ed_math::Editor::default();
        editor.insert(row);
        let text = self.core.para_text(a.block);
        let left = format!("{}\u{FFFC}{}", &text[..a.offset], &text[b.offset..]);
        let read = Read {
            row: editor.row.clone(),
            look: LOOK.into(),
            display: stands_alone(&left, a.offset).then_some(None),
        };
        let shown = ed_math::to_linear(&read.row);
        let object = Inline::new_equation(shown, &read.markup());
        let near = self.core.typing_format(a);
        let format = CharFormat {
            style: near.style,
            size: near.size,
            size_cs: near.size_cs,
            color: near.color,
            ..CharFormat::default()
        };
        let mut text = RichText::default();
        text.push_object(object, format);
        self.history.end_merge();
        let plan = self.core.plan_put(a, b, text);
        let end = plan.after.head;
        if self.run("Insert equation", None, plan).is_err() {
            return false;
        }
        self.history.end_merge();
        let Some(at) = end.offset.checked_sub(MARK) else {
            return false;
        };
        self.enter_equation(Pos::new(end.block, at), |_| editor.caret)
    }

    /// Puts parts in at the caret in an equation.
    pub fn insert_in_equation(&mut self, parts: Row) -> bool {
        self.change_equation("Insert in equation", |_, e| {
            e.insert(parts);
            Change::Built
        })
    }

    /// A sign from the list, as if it were typed.
    pub fn type_in_equation(&mut self, sign: char) -> bool {
        self.change_equation("Insert symbol", |_, e| match e.type_char(sign) {
            Change::None => Change::None,
            _ => Change::Built,
        })
    }

    pub fn change_equation_table(&mut self, change: Table) -> bool {
        self.change_equation("Change matrix", |_, e| {
            e.table(change);
            Change::Built
        })
    }

    /// On a line of its own, or in the line of text. The first needs a line
    /// with nothing else on it.
    pub fn set_equation_display(&mut self, display: bool) -> bool {
        if display && !self.equation_state().is_some_and(|s| s.alone) {
            return false;
        }
        self.change_equation("Equation", |read, _| {
            read.display = match (display, read.display) {
                (true, Some(now)) => Some(now),
                (true, None) => Some(None),
                (false, _) => None,
            };
            Change::Built
        })
    }

    pub fn set_equation_align(&mut self, align: Align) -> bool {
        self.change_equation("Align equation", |read, _| {
            if let Some(now) = &mut read.display {
                *now = Some(align);
            }
            Change::Built
        })
    }

    /// As one types it in one line, or built up from that.
    pub fn build_equation(&mut self, built: bool) -> bool {
        self.change_equation("Equation", |_, e| {
            let line = ed_math::to_linear(&e.row);
            let row = match built {
                true => ed_math::from_linear(&line),
                false => vec![ed_math::Node::text(line)],
            };
            *e = ed_math::Editor::new(row);
            Change::Built
        })
    }

    /// Letters as words: upright, with spaces as in a sentence.
    pub fn toggle_equation_words(&mut self) -> bool {
        let words = self.equation_state().is_some_and(|s| s.words);
        self.equation_letters("Words", |l| l.words = !words);
        self.in_equation()
    }

    /// The equation as text, in LaTeX or as one types it.
    pub fn equation_text(&self, latex: bool) -> Option<String> {
        let open = self.core.open_equation()?;
        let selected = open.editor.selected();
        let row = match selected.is_empty() {
            true => &open.editor.row,
            false => &selected,
        };
        Some(match latex {
            true => ed_math::to_latex(row),
            false => ed_math::to_linear(row),
        })
    }

    /// The paragraph with the equation that the caret is in.
    pub fn equation_block(&self) -> Option<BlockId> {
        Some(self.core.open_equation()?.at.block)
    }
}

fn style_of(bold: bool, italic: bool) -> Option<Style> {
    Some(match (bold, italic) {
        (true, true) => Style::BoldItalic,
        (true, false) => Style::Bold,
        // What letters are by themselves; figures stay upright.
        (false, true) => return None,
        (false, false) => Style::Plain,
    })
}

/// The markup of `look` in another colour.
fn colored(look: &str, rgb: Option<u32>) -> Option<Box<str>> {
    let rgb = rgb?;
    if color_in(look) == Some(rgb) {
        return None;
    }
    let mut out = look.to_string();
    if let Some(from) = out.find("<w:color ")
        && let Some(len) = out[from..].find('>')
    {
        out.replace_range(from..=from + len, "");
    }
    // Its place is before the sizes, behind bold and italic.
    let ends = [
        "<w:spacing",
        "<w:sz",
        "<w:highlight",
        "<w:u ",
        "<w:lang",
        "</w:rPr>",
    ];
    let at = ends.iter().filter_map(|e| out.find(e)).min()?;
    out.insert_str(at, &format!(r#"<w:color w:val="{rgb:06X}"/>"#));
    Some(out.into())
}
