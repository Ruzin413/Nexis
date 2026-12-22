//! The yellow handles that change the form of a shape.

use ed_model::slides::{ShapeId, ShapeKind};
use ed_render::{Color, Item, Point, Rect};
use ed_shapes::EndKind;
use ed_ui::actions::SlideInsertState;
use gpui::{Context, Window};

use super::{HANDLE, Press, SELECT, SlidesView};

const YELLOW: Color = Color(0xFFC000FF);

impl SlidesView {
    /// The yellow handle of the one selected shape at `p` (slide pixels).
    pub(super) fn form_handle_at(&self, p: Point, scale: f32) -> Option<(ShapeId, usize)> {
        let [id] = *self.editor.selected_shapes() else {
            return None;
        };
        if self.editing() || self.cropping {
            return None;
        }
        let tol = (HANDLE + 2.0) / scale;
        let at = self.editor.form_handles(id);
        let hit = |q: &Point| (q.x - p.x).abs() <= tol && (q.y - p.y).abs() <= tol;
        Some((id, at.iter().position(hit)?))
    }

    pub(super) fn press_form(&mut self, id: ShapeId, handle: usize) {
        self.editor.end_merge();
        self.press = Some(Press::Form { id, handle });
    }

    /// The shape changes while the mouse moves.
    pub(super) fn drag_form(
        &mut self,
        (id, handle): (ShapeId, usize),
        to: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = self.editor.drag_form(id, handle, to);
        self.report(r, window, cx);
    }

    pub(super) fn form_marks(&self, to: impl Fn(Point) -> Point, items: &mut Vec<Item>) {
        let [id] = *self.editor.selected_shapes() else {
            return;
        };
        for p in self.editor.form_handles(id) {
            let c = to(p);
            let r = Rect::new(c.x - HANDLE, c.y - HANDLE, 2.0 * HANDLE, 2.0 * HANDLE);
            let path = ed_slides::geom::ellipse(r);
            for (cmds, color, stroke) in [(path.clone(), YELLOW, None), (path, SELECT, Some(1.0))] {
                items.push(Item::Path {
                    cmds,
                    color,
                    stroke,
                });
            }
        }
    }

    /// What of the Insert tab fits the selection.
    pub(super) fn insert_state(&self) -> SlideInsertState {
        let e = &self.editor;
        let line = || {
            let [id] = *e.selected_shapes() else {
                return None;
            };
            let s = e.presentation().shape(e.current_slide()?, id)?;
            let ShapeKind::Auto(a) = &s.kind else {
                return None;
            };
            if !ed_slides::form::is_line(a.geometry.preset_name()) {
                return None;
            }
            let ends = s.outline.as_ref().map(|o| o.ends).unwrap_or_default();
            Some([ends.start, ends.end].map(|x| x.kind != EndKind::None))
        };
        SlideInsertState {
            shape: !e.form_targets().is_empty(),
            chart: self.chart_chosen(),
            diagram: e.diagram().is_some(),
            diagram_text: e.diagram_source().is_some(),
            action: !e.selected_shapes().is_empty(),
            line: line(),
        }
    }
}
