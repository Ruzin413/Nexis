//! Pictures of equations, for galleries of them.

use ed_math::Row;
use ed_render::{PathCmd, Point, Rect};
use ed_text::Shaper;

use super::equation::{Face, drawn};

/// A part of a picture: its outline, the width of its line if it is not
/// filled, and whether it is a place to fill in.
pub type ArtPart = (Vec<PathCmd>, Option<f32>, bool);

/// Outlines of an equation, with its left and upper corner at 0, 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EquationArt {
    pub parts: Vec<ArtPart>,
    pub width: f32,
    pub height: f32,
}

/// Draws equations without a document.
pub struct EquationPainter {
    face: Face,
}

impl EquationPainter {
    /// `None` without a font for equations.
    pub fn new<S: Shaper>(shaper: &S) -> Option<Self> {
        Some(Self {
            face: Face::find(shaper)?,
        })
    }

    /// In letters of `size`, or smaller where it would be larger than `room`.
    pub fn draw<S: Shaper>(
        &self,
        shaper: &S,
        row: &Row,
        size: f32,
        room: (f32, f32),
    ) -> EquationArt {
        let first = drawn(&self.face, shaper, row, size);
        let high = |l: &ed_math::Layout| l.ascent + l.descent;
        let fit = (room.0 / first.width.max(1.0)).min(room.1 / high(&first).max(1.0));
        let l = match fit < 1.0 {
            true => drawn(&self.face, shaper, row, size * fit * 0.98),
            false => first,
        };
        let mut parts: Vec<ArtPart> = Vec::new();
        let place = |p: Point| Point::new(p.x, p.y + l.ascent);
        let filled = |cmds: &[PathCmd]| cmds.iter().map(|c| c.map(place)).collect::<Vec<_>>();
        for run in &l.runs {
            for g in &run.glyphs {
                let cmds = shaper.outline(g.font, g.id, run.size);
                let to = Point::new(run.origin.x + g.x, run.origin.y + g.y);
                let moved: Vec<_> = cmds
                    .iter()
                    .map(|c| c.map(|p| Point::new(p.x + to.x, p.y + to.y)))
                    .collect();
                if !moved.is_empty() {
                    parts.push((filled(&moved), None, false));
                }
            }
        }
        for r in &l.rules {
            parts.push((filled(&super::equation::frame(r.rect)), None, false));
        }
        for s in &l.strokes {
            parts.push((filled(&s.path), Some(s.width), false));
        }
        for r in &l.empty {
            let r = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0);
            parts.push((filled(&super::equation::frame(r)), Some(1.0), true));
        }
        EquationArt {
            parts,
            width: l.width,
            height: high(&l),
        }
    }
}
