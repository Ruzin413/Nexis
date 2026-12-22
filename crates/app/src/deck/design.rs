//! The size of the slides and the variants of the theme.

use ed_model::doc::Emu;
use ed_model::slides::{SlideError, SlideSize};
use ed_ui::actions::{SLIDE_SIZES, SlideDesignCommand, SlideDesignState};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, Window};

use super::{EMU_PER_POINT, SlidesView};

const CUSTOM: usize = SLIDE_SIZES.len();
/// Points. 1 to 56 inches, as in PowerPoint.
const LEAST: f64 = 72.0;
const MOST: f64 = 4032.0;

fn emu(points: f64) -> Emu {
    (points * f64::from(EMU_PER_POINT)).round() as Emu
}

fn points(v: Emu) -> f64 {
    v as f64 / f64::from(EMU_PER_POINT)
}

fn known(size: (Emu, Emu)) -> usize {
    let same = SLIDE_SIZES.iter().position(|s| s.2 == size);
    same.unwrap_or(CUSTOM)
}

/// What the dialog asks for, if it is all there.
fn asked(form: &Form) -> Option<(Emu, Emu)> {
    // A name stands for its exact numbers, whatever unit is shown.
    if let Some(s) = form.chosen("name").and_then(|i| SLIDE_SIZES.get(i)) {
        return Some(s.2);
    }
    Some((emu(form.number("width")?), emu(form.number("height")?)))
}

fn follow(form: &mut Form, changed: &str, cx: &mut Context<Form>) {
    match changed {
        "name" => {
            let Some(s) = form.chosen("name").and_then(|i| SLIDE_SIZES.get(i)) else {
                return;
            };
            form.set_number("width", Some(points(s.2.0)), cx);
            form.set_number("height", Some(points(s.2.1)), cx);
        }
        "turned" => {
            let (Some(w), Some(h)) = (form.number("width"), form.number("height")) else {
                return;
            };
            if (w < h) != (form.chosen("turned") == Some(1)) && w != h {
                form.set_number("width", Some(h), cx);
                form.set_number("height", Some(w), cx);
                form.set_chosen("name", Some(known((emu(h), emu(w)))), cx);
            }
            return;
        }
        "width" | "height" => form.set_chosen("name", Some(CUSTOM), cx),
        _ => return,
    }
    if let (Some(w), Some(h)) = (form.number("width"), form.number("height")) {
        form.set_chosen("turned", Some(usize::from(w < h)), cx);
    }
}

impl SlidesView {
    pub(super) fn design_state(&self) -> SlideDesignState {
        let size = self.editor.presentation().size;
        let variants = self.editor.variants();
        let slide = self.editor.current_slide();
        let now = slide.and_then(|s| self.editor.presentation().colors(s));
        let now = now.map(|x| x.0.colors);
        SlideDesignState {
            size: (size.width, size.height),
            variants,
            variant: variants.and_then(|v| v.iter().position(|c| Some(*c) == now)),
        }
    }

    pub(super) fn design(
        &mut self,
        command: SlideDesignCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        match command {
            SlideDesignCommand::Variant(i) => self.editor.set_variant(i),
            SlideDesignCommand::Size(width, height) => {
                let size = SlideSize { width, height };
                self.editor.set_slide_size(size, false)
            }
            SlideDesignCommand::AskSize => {
                self.ask_size(window, cx);
                Ok(())
            }
        }
    }

    fn ask_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.editor.presentation().size;
        let names = SLIDE_SIZES.iter().map(|s| s.0).chain(["Custom"]);
        let length = |id, v| Input::length(id, points(v)).range(LEAST, MOST);
        let view = cx.entity();
        Dialog::new("Slide Size")
            .rows([
                Row::new(
                    "Size",
                    Input::pick("name", names, known((size.width, size.height))),
                ),
                Row::new("Width", length("width", size.width)),
                Row::new("Height", length("height", size.height)),
                Row::new(
                    "Direction",
                    Input::choice(
                        "turned",
                        ["Landscape", "Portrait"],
                        usize::from(size.width < size.height),
                    ),
                ),
                Row::new(
                    "Content",
                    Input::choice("fill", ["Fit on the slide", "Fill the slide"], 0),
                ),
                Row::note("Shapes keep their form. Filling may put some over the edge."),
            ])
            .on_change(|form, changed, _, cx| follow(form, changed, cx))
            .on_ok(move |form, window, cx| {
                let Some((width, height)) = asked(form) else {
                    return Err("Give a width and a height.".into());
                };
                let fill = form.chosen("fill") == Some(1);
                view.update(cx, |v, cx| {
                    let r = v.editor.set_slide_size(SlideSize { width, height }, fill);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}
