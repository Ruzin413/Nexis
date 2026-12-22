//! Fancy Text: the ready-made looks of letters, and text bent into a form.

use std::rc::Rc;

use ed_model::doc::Color;
use ed_model::slides::{Fill, LetterFill, Outline, ShadowSetting, SlideError, SlideId};
use ed_slides::fancy::{FancyStyle, styles};
use ed_ui::actions::{FancyPicture, SlideFancyState};
use gpui::{Context, Window};

use super::SlidesView;

/// The styles as pictures, with the colors as `rgb` gives them.
pub(crate) fn pictures(rgb: impl Fn(&Color) -> u32) -> Vec<FancyPicture> {
    let picture = |s: FancyStyle| FancyPicture {
        name: s.name,
        fill: match &s.look.fill {
            None => vec![rgb(&s.color)],
            Some(LetterFill::None) => Vec::new(),
            Some(LetterFill::Gradient(g)) => g.stops.iter().map(|s| rgb(&s.color)).collect(),
        },
        line: s.look.outline.as_ref().and_then(|l| line_color(l, &rgb)),
        shadow: match &s.look.shadow {
            Some(ShadowSetting::On(s)) => {
                let alpha = (s.alpha.min(100_000) * 255 / 100_000) as u8;
                Some((rgb(&s.color), alpha))
            }
            _ => None,
        },
    };
    styles().into_iter().map(picture).collect()
}

fn line_color(l: &Outline, rgb: &impl Fn(&Color) -> u32) -> Option<u32> {
    match &l.fill {
        Some(Fill::Solid(c)) => Some(rgb(c)),
        _ => None,
    }
}

impl SlidesView {
    pub(super) fn fancy_state(&self) -> SlideFancyState {
        let e = &self.editor;
        let pres = e.presentation();
        let slide = e.current_slide().unwrap_or(SlideId(0));
        let rgb = |c: &Color| pres.rgb(slide, c);
        let text = self.editing() || e.can_bend();
        let look = if text {
            e.letter_look()
        } else {
            Default::default()
        };
        let known = |name: &str| ed_shapes::warp_names().find(|n| *n == name);
        SlideFancyState {
            styles: Rc::new(pictures(rgb)),
            text,
            bends: e.can_bend(),
            form: e.warp().and_then(known),
            line: look.outline.as_ref().and_then(|l| line_color(l, &rgb)),
            shadow: matches!(look.shadow, Some(ShadowSetting::On(_))),
        }
    }

    pub(super) fn fancy(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(style) = styles().get(i) {
            let r = self.editor.insert_fancy(style);
            self.report(r, w, cx);
        }
    }

    pub(super) fn letter_line(&mut self, rgb: Option<u32>) -> Result<(), SlideError> {
        self.editor.change_look(|look| {
            look.outline = rgb.map(|c| Outline {
                width: look.outline.as_ref().and_then(|l| l.width).or(Some(9_525)),
                fill: Some(Fill::Solid(Color::Rgb(c))),
                ..Outline::default()
            });
        })
    }

    pub(super) fn letter_shadow(&mut self, on: bool) -> Result<(), SlideError> {
        self.editor
            .change_look(|look| look.shadow = on.then(|| ShadowSetting::On(Default::default())))
    }
}
