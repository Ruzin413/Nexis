//! The numbers beside shapes that say on which click their effects play,
//! while the animation pane is open.

use ed_model::slides::{AnimationStart, ShapeId};
use ed_render::{Color, Item, Point, Rect};
use ed_text::Shaper;

use super::{Geometry, SlidesView};

const WIDE: f32 = 20.0;
const HIGH: f32 = 16.0;

/// The effects with the number of the click each plays on; 0 is before the
/// first one.
fn clicks(starts: impl Iterator<Item = AnimationStart>) -> impl Iterator<Item = usize> {
    starts.scan(0, |n, start| {
        *n += usize::from(start == AnimationStart::OnClick);
        Some(*n)
    })
}

impl SlidesView {
    /// Where each effect's number is in the element: down the left side of
    /// its shape, all of them on what is seen of the slide.
    fn effect_places(&mut self, g: &Geometry) -> Vec<(usize, usize, Rect)> {
        if !self.animation_pane {
            return Vec::new();
        }
        let listed = self.editor.listed_animations();
        let Some(scene) = self.editor.scene(self.editor.current()) else {
            return Vec::new();
        };
        let all = self.editor.animations();
        let numbers = clicks(listed.iter().map(|i| all[*i].start));
        let mut before: Vec<ShapeId> = Vec::new();
        let mut places = Vec::new();
        for (&i, click) in listed.iter().zip(numbers) {
            let shape = all[i].shape;
            let Some(b) = scene.shape(shape).map(|s| s.bounds()) else {
                continue;
            };
            let above = before.iter().filter(|s| **s == shape).count() as f32;
            before.push(shape);
            let p = g.to_element().point(Point::new(b.x, b.y));
            let c = g.canvas;
            let x = (p.x - WIDE - 4.0).clamp(c.x, (c.x + c.w - WIDE).max(c.x));
            let y = (p.y + above * (HIGH + 2.0)).clamp(c.y, (c.y + c.h - HIGH).max(c.y));
            places.push((i, click, Rect::new(x, y, WIDE, HIGH)));
        }
        places
    }

    pub(super) fn effect_marks(&mut self, g: &Geometry, items: &mut Vec<Item>) {
        let chosen = self.editor.chosen_animations();
        for (i, click, r) in self.effect_places(g) {
            let on = chosen.contains(&i);
            let (paper, ink) = match on {
                true => (Color(0xC43E1CFF), Color(0xFFFFFFFF)),
                false => (Color(0xF3F3F3FF), Color(0x333333FF)),
            };
            let inside = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
            for (rect, color) in [(r, Color(0x8A8A8AFF)), (inside, paper)] {
                items.push(Item::Rect { rect, color });
            }
            let label = self.editor.shaper().shape(&click.to_string(), 11.0);
            items.push(Item::Glyphs {
                origin: Point::new(r.x + (r.w - label.width) / 2.0, r.y + 12.0),
                size: 11.0,
                color: ink,
                glyphs: label.glyphs,
            });
        }
    }

    /// The effect whose number is at `p` in the element.
    pub(super) fn effect_mark_at(&mut self, g: &Geometry, p: Point) -> Option<usize> {
        let places = self.effect_places(g);
        let hit = |r: &Rect| p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;
        places.iter().rev().find(|x| hit(&x.2)).map(|x| x.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_are_numbered_by_the_click_they_play_on() {
        use AnimationStart::{AfterPrevious as After, OnClick as Click, WithPrevious as With};
        let of = |s: &[AnimationStart]| clicks(s.iter().copied()).collect::<Vec<_>>();
        assert_eq!(of(&[With, Click, After, Click, With]), [0, 1, 1, 2, 2]);
        assert_eq!(of(&[Click]), [1]);
    }
}
