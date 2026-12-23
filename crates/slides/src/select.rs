//! The shapes of a slide by name: to select, hide, rename and restack them.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Shape, ShapeId, SlideError};
use ed_text::Shaper;

use crate::editor::SlideEditor;

/// A line of the Selection Pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedShape {
    pub id: ShapeId,
    pub name: String,
    /// How many groups it is in.
    pub depth: usize,
    pub hidden: bool,
    pub chosen: bool,
}

impl<S: Shaper> SlideEditor<S> {
    /// The shapes of the slide, the one on top first, those of a group
    /// below it.
    pub fn shape_list(&self) -> Vec<ListedShape> {
        fn list(shapes: &[Shape], depth: usize, chosen: &[ShapeId], out: &mut Vec<ListedShape>) {
            for s in shapes.iter().rev() {
                out.push(ListedShape {
                    id: s.id,
                    name: s.name.clone(),
                    depth,
                    hidden: s.hidden,
                    chosen: chosen.contains(&s.id),
                });
                if let Some(g) = &s.group {
                    list(&g.shapes, depth + 1, chosen, out);
                }
            }
        }
        let mut out = Vec::new();
        let slide = self.current_slide().and_then(|s| self.deck.pres.slide(s));
        if let Some(s) = slide {
            list(&s.shapes, 0, &self.deck.view.shapes, &mut out);
        }
        out
    }

    fn set_names(
        &mut self,
        label: &str,
        shapes: &[ShapeId],
        change: impl Fn(&mut String, &mut bool),
    ) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let mut ops = Vec::new();
        for id in shapes {
            let shape = self.deck.pres.slide(slide).and_then(|s| s.find_shape(*id));
            let shape = shape.ok_or(SlideError::NoShape(slide, *id))?;
            let (mut name, mut hidden) = (shape.name.clone(), shape.hidden);
            change(&mut name, &mut hidden);
            if (&name, hidden) != (&shape.name, shape.hidden) {
                ops.push(SlideOp::SetName {
                    slide,
                    shape: *id,
                    name,
                    hidden,
                });
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.end_merge();
        self.edit(label, None, ops, |_, view| view.clone())
    }

    pub fn rename_shape(&mut self, shape: ShapeId, name: &str) -> Result<(), SlideError> {
        self.set_names("Rename Object", &[shape], |n, _| *n = name.to_string())
    }

    /// Hidden shapes are kept in the file and not drawn.
    pub fn show_shapes(&mut self, shapes: &[ShapeId], show: bool) -> Result<(), SlideError> {
        let label = if show { "Show Object" } else { "Hide Object" };
        self.set_names(label, shapes, |_, hidden| *hidden = !show)
    }

    /// Moves the selected shapes one step to the front or to the back.
    pub fn step_shapes(&mut self, front: bool) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let Some(s) = self.deck.pres.slide(slide) else {
            return Ok(());
        };
        let mut order: Vec<ShapeId> = s.shapes.iter().map(|x| x.id).collect();
        let chosen = |id: &ShapeId| self.deck.view.shapes.contains(id);
        let mut ops = Vec::new();
        let mut step = |from: usize, to: usize, order: &mut Vec<ShapeId>| {
            if chosen(&order[from]) && !chosen(&order[to]) {
                ops.push(SlideOp::ReorderShape {
                    slide,
                    shape: order[from],
                    index: to,
                });
                order.swap(from, to);
            }
        };
        if front {
            for i in (1..order.len()).rev() {
                step(i - 1, i, &mut order);
            }
        } else {
            for i in 1..order.len() {
                step(i, i - 1, &mut order);
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        let label = match front {
            true => "Bring Forward",
            false => "Send Backward",
        };
        self.end_merge();
        self.edit(label, None, ops, |_, view| view.clone())
    }
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
