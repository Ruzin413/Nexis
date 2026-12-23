//! What the tabs of a shape and a picture do besides what Home does.

use ed_model::doc::Emu;
use ed_model::slides::{ShapeKind, TextLoc};
use ed_slides::select_format::ShapeChange;
use ed_ui::actions::{SlideShapeCommand as S, SlideShapeState};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::tools::PictureFor;
use super::{EMU_PER_POINT, SlidesView};

impl SlidesView {
    pub(super) fn shape_state(&self) -> SlideShapeState {
        let e = &self.editor;
        let points = |v: Emu| v as f64 / f64::from(EMU_PER_POINT);
        let ids = e.selected_shapes();
        let place = ids.first().and_then(|id| e.transform_of(*id));
        let shape = match (e.current_slide(), ids) {
            (Some(slide), [id]) => e.presentation().shape(slide, *id),
            _ => None,
        };
        SlideShapeState {
            size: place.map(|t| (points(t.width), points(t.height))),
            can_turn: e.can_turn(),
            can_group: e.can_group(),
            can_ungroup: e.can_ungroup(),
            three: ids.len() > 2,
            can_type: shape.is_some_and(|s| matches!(&s.kind, ShapeKind::Auto(a) if !a.connector)),
            one: ids.len() == 1,
        }
    }

    pub(super) fn shape_command(
        &mut self,
        command: S,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let emu = |points: f64| (points * f64::from(EMU_PER_POINT)).round() as Emu;
        let first = self.editor.selected_shapes().first().copied();
        let size = first.and_then(|id| self.editor.transform_of(id));
        let e = &mut self.editor;
        e.end_merge();
        let r = match (command, size) {
            (S::Width(w), Some(t)) => {
                e.change_shape("tab-size", &ShapeChange::Size(emu(w), t.height))
            }
            (S::Height(h), Some(t)) => {
                e.change_shape("tab-size", &ShapeChange::Size(t.width, emu(h)))
            }
            (S::Width(_) | S::Height(_), None) => Ok(()),
            (S::Turn(degrees), _) => e.turn_shapes(degrees),
            (S::Flip { across }, _) => e.flip_shapes(across),
            (S::EditText, _) => {
                if let (Some(slide), Some(id)) = (e.current_slide(), first) {
                    e.edit_text_at(TextLoc::shape(slide, id).at(0, 0));
                    e.select_all_text();
                }
                Ok(())
            }
            (S::AltText, _) => return self.ask_alt_text(window, cx),
            (S::ResetPicture, _) => {
                let r = e.reset_picture();
                self.cropping = false;
                r
            }
            (S::ReplacePicture, _) => {
                return self.pick_picture(PictureFor::Replace, window, cx);
            }
        };
        self.report(r, window, cx);
    }

    fn ask_alt_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = self.editor.description().map(str::to_string) else {
            return;
        };
        let view = cx.entity();
        Dialog::new("Alt Text")
            .rows([
                Row::note("What does it show, for somebody who cannot see it?"),
                Row::wide(Input::text("words", now).lines(4)),
            ])
            .on_ok(move |form, window, cx| {
                let words = form.text("words").to_string();
                view.update(cx, |v, cx| {
                    let r = v.editor.describe(&words);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}
