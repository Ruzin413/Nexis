//! The outline in place of the small slides: every title and text as one
//! list to type in.

use ed_editor::Motion;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_slides::outline::{Outline, OutlineHit, OutlineStep};
use ed_text::Shaper;
use gpui::{Context, KeyBinding, MouseDownEvent, Window, actions};

use super::{ACCENT, CONTEXT, Geometry, Layers, Press, STRIP, SlidesView, number_color};

actions!(
    slide_outline,
    [NextText, Deeper, Higher, TitlesOnly, AllText]
);

/// How wide the outline is.
pub(super) const WIDTH: f32 = 340.0;
const HERE: Color = Color(0xFFFFFFFF);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-enter", NextText, c),
        KeyBinding::new("alt-shift-right", Deeper, c),
        KeyBinding::new("alt-shift-left", Higher, c),
        KeyBinding::new("alt-shift-1", TitlesOnly, c),
        KeyBinding::new("alt-shift-a", AllText, c),
    ]
}

#[derive(Default)]
pub(super) struct OutlineList {
    list: Outline,
    scroll: f32,
    /// The caret is in the outline, not on the slide.
    active: bool,
    /// Where Up and Down aim.
    goal: Option<f32>,
    /// The caret is to be seen when the outline is drawn next.
    reveal: bool,
}

impl SlidesView {
    pub(super) fn toggle_outline(&mut self) {
        self.outline = match self.outline.take() {
            Some(_) => None,
            None => Some(OutlineList {
                reveal: true,
                ..OutlineList::default()
            }),
        };
        self.zoom.wide = self.outline.is_some();
        self.followed = None;
    }

    /// Shows only the titles, or all text again.
    pub(super) fn outline_titles(&mut self, only: Option<bool>) {
        if let Some(o) = &mut self.outline {
            o.list.titles_only = only.unwrap_or(!o.list.titles_only);
            o.reveal = true;
        }
    }

    pub(super) fn titles_only(&self) -> bool {
        self.outline.as_ref().is_some_and(|o| o.list.titles_only)
    }

    /// Whether what is typed goes to the outline.
    pub(super) fn in_outline(&self) -> bool {
        self.outline.as_ref().is_some_and(|o| o.active) && self.editing()
    }

    /// The caret in the outline is to be seen.
    pub(super) fn reveal_outline(&mut self) {
        if let Some(o) = &mut self.outline {
            o.reveal |= o.active;
        }
    }

    pub(super) fn leave_outline(&mut self) {
        if let Some(o) = &mut self.outline {
            o.active = false;
        }
    }

    pub(super) fn outline_down(
        &mut self,
        ev: &MouseDownEvent,
        at: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.outline else { return };
        let hit = o.list.hit(Point::new(at.x, at.y + o.scroll));
        o.goal = None;
        o.active = matches!(hit, Some(OutlineHit::Text(_)));
        self.strip_active = !o.active;
        match hit {
            Some(OutlineHit::Text(pos)) => {
                self.editor.outline_select(pos, ev.modifiers.shift);
                self.press = Some(Press::Outline);
                if ev.click_count == 2 {
                    self.editor.move_caret(Motion::WordLeft, false);
                    self.editor.move_caret(Motion::WordRight, true);
                } else if ev.click_count > 2 {
                    self.editor.move_caret(Motion::LineStart, false);
                    self.editor.move_caret(Motion::LineEnd, true);
                }
            }
            Some(OutlineHit::Slide(i)) => self.editor.go_to(i),
            None => {}
        }
        self.followed = Some(self.editor.current());
        self.changed(window, cx);
    }

    pub(super) fn outline_drag(&mut self, at: Point) {
        let Some(o) = &self.outline else { return };
        let hit = o.list.hit(Point::new(at.x, at.y + o.scroll));
        let here = self.editor.editing_text();
        if let Some(OutlineHit::Text(pos)) = hit
            && here == Some(pos.loc)
        {
            self.editor.outline_select(pos, true);
        }
    }

    pub(super) fn scroll_outline(&mut self, dy: f32) {
        let height = self.geometry.map_or(0.0, |g| g.height);
        if let Some(o) = &mut self.outline {
            let most = (o.list.height() - height).max(0.0);
            o.scroll = (o.scroll + dy).clamp(0.0, most);
        }
    }

    /// Moves the caret where the outline goes on and the slide does not.
    /// False when the slide's own way is right.
    pub(super) fn outline_motion(&mut self, m: Motion, extend: bool) -> bool {
        if !self.in_outline() {
            return false;
        }
        let Some((_, at)) = self.editor.text_selection() else {
            return false;
        };
        let Some(o) = &mut self.outline else {
            return false;
        };
        o.reveal = true;
        let pres = self.editor.presentation();
        let paras = pres.text(at.loc).map_or(0, |t| t.paragraphs.len());
        let end = pres
            .paragraph(at.loc, at.para)
            .is_none_or(|p| p.text.text.len() == at.offset);
        let first = at.para == 0 && at.offset == 0;
        let last = at.para + 1 >= paras && end;
        let step = match m {
            Motion::Up => OutlineStep::Up,
            Motion::Down => OutlineStep::Down,
            Motion::Left | Motion::WordLeft if first && !extend => OutlineStep::Before,
            Motion::Right | Motion::WordRight if last && !extend => OutlineStep::After,
            _ => {
                o.goal = None;
                return false;
            }
        };
        let x = match (o.goal, o.list.caret(at)) {
            (Some(x), _) => x,
            (None, Some(r)) => r.x,
            (None, None) => 0.0,
        };
        let vertical = matches!(m, Motion::Up | Motion::Down);
        o.goal = vertical.then_some(x);
        let to = o.list.step(at, step, x);
        if let Some(to) = to.filter(|to| !extend || to.loc == at.loc) {
            self.editor.outline_select(to, extend);
            self.followed = Some(self.editor.current());
        }
        true
    }

    fn outline_edit(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<(), ed_model::slides::SlideError>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = edit(self);
        if let Some(o) = &mut self.outline {
            o.reveal = true;
            o.goal = None;
        }
        self.followed = Some(self.editor.current());
        self.report(r, w, cx);
    }

    pub(super) fn outline_enter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.outline_edit(|v| v.editor.outline_enter(), w, cx);
    }

    /// A level deeper or higher.
    pub(super) fn outline_level(&mut self, deeper: bool, w: &mut Window, cx: &mut Context<Self>) {
        let edit = |v: &mut Self| match deeper {
            true => v.editor.outline_deeper(),
            false => v.editor.outline_higher(),
        };
        self.outline_edit(edit, w, cx);
    }

    pub(super) fn next_text(&mut self, _: &NextText, w: &mut Window, cx: &mut Context<Self>) {
        if self.editing() {
            self.outline_edit(|v| v.editor.outline_next(), w, cx);
        }
    }

    pub(super) fn deeper(&mut self, _: &Deeper, w: &mut Window, cx: &mut Context<Self>) {
        if self.in_outline() {
            self.outline_level(true, w, cx);
        } else if self.editing() {
            let r = self.editor.change_level(1);
            self.report(r, w, cx);
        }
    }

    pub(super) fn higher(&mut self, _: &Higher, w: &mut Window, cx: &mut Context<Self>) {
        if self.in_outline() {
            self.outline_level(false, w, cx);
        } else if self.editing() {
            let r = self.editor.change_level(-1);
            self.report(r, w, cx);
        }
    }

    pub(super) fn titles_key(&mut self, _: &TitlesOnly, _: &mut Window, cx: &mut Context<Self>) {
        self.outline_titles(Some(true));
        cx.notify();
    }

    pub(super) fn all_text_key(&mut self, _: &AllText, _: &mut Window, cx: &mut Context<Self>) {
        self.outline_titles(Some(false));
        cx.notify();
    }

    /// The outline as it is seen; false when small slides are shown instead.
    pub(super) fn outline_layers(
        &mut self,
        g: &Geometry,
        focused: bool,
        layers: &mut Layers,
    ) -> bool {
        let typing = self.in_outline();
        let Some(o) = &mut self.outline else {
            return false;
        };
        self.editor.update_outline(&mut o.list, g.strip);
        let cur = self.editor.current();
        // Follows the slide shown, and the caret while it is typed here.
        let caret = self.editor.text_selection().map(|(_, at)| at);
        let caret = caret.filter(|_| typing).and_then(|at| o.list.caret(at));
        if std::mem::take(&mut o.reveal) || self.followed != Some(cur) {
            self.followed = Some(cur);
            let place = match caret {
                Some(r) => Some((r.y - 4.0, r.y + r.h + 4.0)),
                None => o.list.place(cur),
            };
            if let Some((top, foot)) = place {
                if foot > o.scroll + g.height {
                    o.scroll = foot - g.height;
                }
                o.scroll = o.scroll.min(top);
            }
        }
        let most = (o.list.height() - g.height).max(0.0);
        o.scroll = o.scroll.clamp(0.0, most);
        let mut items = Vec::new();
        for i in o.list.seen(o.scroll, o.scroll + g.height) {
            let Some((top, foot)) = o.list.place(i) else {
                continue;
            };
            let y = top - o.scroll;
            if i == cur {
                items.push(Item::Rect {
                    rect: Rect::new(4.0, y, g.strip - 9.0, foot - top),
                    color: HERE,
                });
                items.push(Item::Rect {
                    rect: Rect::new(4.0, y, 3.0, foot - top),
                    color: ACCENT,
                });
            }
            let label = (i + 1).to_string();
            let shaped = self.editor.shaper().shape(&label, 12.0);
            items.push(Item::Glyphs {
                origin: Point::new(26.0 - shaped.width, y + 19.0),
                size: 12.0,
                color: if i == cur { ACCENT } else { number_color() },
                glyphs: shaped.glyphs,
            });
            let origin = Point::new(0.0, -o.scroll);
            let own = typing && focused;
            items.extend(self.editor.outline_items(&o.list, i, origin, own));
        }
        let area = Rect::new(0.0, 0.0, g.strip - 1.0, g.height);
        layers.clipped(area, DisplayList { items });
        true
    }
}

/// How wide the list left of the slide is.
pub(super) fn strip_width(outline: bool) -> f32 {
    if outline { WIDTH } else { STRIP }
}
