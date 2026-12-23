//! Turning and mirroring the selected shapes, each about its own middle.

use ed_model::slides::{Shape, ShapeKind, SlideError, Transform};
use ed_text::Shaper;

use crate::SlideEditor;

/// 60,000ths of a degree.
const DEGREE: i32 = 60_000;
const FULL_TURN: i32 = 360 * DEGREE;

fn turns(s: &Shape) -> bool {
    matches!(s.kind, ShapeKind::Auto(_) | ShapeKind::Picture(_)) || s.group.is_some()
}

impl<S: Shaper> SlideEditor<S> {
    /// Tables, charts and diagrams stay upright.
    pub fn can_turn(&self) -> bool {
        let slide = self.current_slide().and_then(|s| self.deck.pres.slide(s));
        let ids = self.deck.view.shapes.iter();
        slide.is_some_and(|slide| ids.filter_map(|id| slide.find_shape(*id)).any(turns))
    }

    fn change_places(
        &mut self,
        label: &str,
        change: impl Fn(&mut Transform),
    ) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let pres = &self.deck.pres;
        let mut places = Vec::new();
        for id in &self.deck.view.shapes {
            if !pres.shape(slide, *id).is_some_and(turns) {
                continue;
            }
            if let Some(mut t) = pres.placed_transform(slide, *id) {
                change(&mut t);
                places.push((*id, t));
            }
        }
        if places.is_empty() {
            return Ok(());
        }
        let ops = pres.place_shapes(slide, &places)?;
        self.history.end_merge();
        self.edit_keeping_view(label, ops)
    }

    /// Degrees to the right.
    pub fn turn_shapes(&mut self, degrees: i32) -> Result<(), SlideError> {
        let by = degrees % 360 * DEGREE;
        self.change_places("Rotate", |t| {
            t.rotation = (t.rotation % FULL_TURN + by).rem_euclid(FULL_TURN);
        })
    }

    /// Left becomes right, or else top becomes bottom.
    pub fn flip_shapes(&mut self, across: bool) -> Result<(), SlideError> {
        self.change_places("Flip", |t| {
            match across {
                true => t.flip_h = !t.flip_h,
                false => t.flip_v = !t.flip_v,
            }
            // What leaned to the right leans to the left in a mirror.
            t.rotation = (-(t.rotation % FULL_TURN)).rem_euclid(FULL_TURN);
        })
    }
}
