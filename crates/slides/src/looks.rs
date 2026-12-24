//! How shapes and slides look: gradients, line styles, shadows, groups,
//! lining up, backgrounds, themes, notes and transitions. Every command is
//! one undo step.

use ed_model::doc::{Color, Emu, Theme};
use ed_model::slide_ops::{AlignShapes, ArrangeIn, Axis, SlideOp};
use ed_model::slides::{
    Background, FillDetail, Outline, Shadow, ShadowSetting, ShapeId, SlideError, SlideId,
    Transition,
};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

/// Undo merge key for typing notes.
const NOTES: u64 = 5;

/// Colours of a built-in theme: dark 1, light 1, dark 2, light 2, accents 1
/// to 6, link and followed link.
pub const COLOR_THEMES: [(&str, [u32; 12]); 6] = [
    (
        "Standard",
        [
            0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
            0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
        ],
    ),
    (
        "Himal",
        [
            0x102A43, 0xFFFFFF, 0x243B53, 0xF0F4F8, 0x1F6FB2, 0x2CB1BC, 0xF0B429, 0xDE3A11,
            0x7B8794, 0x3EBD93, 0x1F6FB2, 0x6B4E9B,
        ],
    ),
    (
        "Forest",
        [
            0x1B2A21, 0xFFFFFF, 0x274E37, 0xEEF5EE, 0x2F855A, 0x9AAE2C, 0xD69E2E, 0xB7791F,
            0x4A6FA5, 0x805AD5, 0x276749, 0x6B4E9B,
        ],
    ),
    (
        "Sunset",
        [
            0x2D1B2E, 0xFFFFFF, 0x5B2A4A, 0xFFF5EE, 0xD6453D, 0xF08A24, 0xF6C445, 0x8E3B73,
            0x4F6DB8, 0x3E9C8F, 0xB83280, 0x744C9E,
        ],
    ),
    (
        "Slate",
        [
            0x1A202C, 0xFFFFFF, 0x2D3748, 0xEDF2F7, 0x4A5568, 0x3182CE, 0x38B2AC, 0xDD6B20,
            0x805AD5, 0xE53E3E, 0x2B6CB0, 0x6B46C1,
        ],
    ),
    (
        "Night",
        [
            0xF5F7FA, 0x161B26, 0xD5DCE8, 0x242C3D, 0x63B3ED, 0xF6AD55, 0x68D391, 0xFC8181,
            0xB794F4, 0x4FD1C5, 0x90CDF4, 0xD6BCFA,
        ],
    ),
];

/// Heading and body fonts of a built-in theme.
pub const FONT_THEMES: [(&str, &str, &str); 4] = [
    ("Calibri", "Calibri Light", "Calibri"),
    ("Arial", "Arial", "Arial"),
    ("Cambria and Calibri", "Cambria", "Calibri"),
    ("Georgia", "Georgia", "Georgia"),
];

/// Built-in themes: a place in [`COLOR_THEMES`], whose name they have, and
/// one in [`FONT_THEMES`].
pub const THEMES: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (3, 3), (4, 1), (5, 0)];

/// Which built-in theme, colors and fonts a presentation has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Built {
    pub theme: Option<usize>,
    pub colors: Option<usize>,
    pub fonts: Option<usize>,
}

impl<S: Shaper> SlideEditor<S> {
    /// Applies `ops` as one undo step with the selection kept.
    pub(crate) fn change(&mut self, label: &str, ops: Vec<SlideOp>) -> Result<(), SlideError> {
        self.history.end_merge();
        let r = self.edit(label, None, ops, |_, v| v.clone());
        self.history.end_merge();
        r
    }

    fn slide_id(&self) -> Result<SlideId, SlideError> {
        self.deck.view.slide.ok_or(SlideError::NoSlide(SlideId(0)))
    }

    // ---- Shapes ----

    /// Fills the selected shapes with a gradient or a picture that is in
    /// the presentation's media.
    pub fn fill_with(&mut self, detail: FillDetail) -> Result<(), SlideError> {
        let slide = self.slide_id()?;
        let ids = self.drawable_selected().into_iter();
        let ops = ids.map(|id| SlideOp::fill_shape(slide, id, detail.clone()));
        let ops = ops.collect();
        self.change("Fill", ops)
    }

    fn change_outline(
        &mut self,
        label: &str,
        change: impl Fn(&mut Outline),
    ) -> Result<(), SlideError> {
        let slide = self.slide_id()?;
        let mut ops = Vec::new();
        for id in self.drawable_selected() {
            let now = self.deck.pres.shape(slide, id);
            let mut o = now.and_then(|s| s.outline.clone()).unwrap_or_default();
            change(&mut o);
            ops.push(SlideOp::SetOutline {
                slide,
                shape: id,
                outline: Some(o),
            });
        }
        self.change(label, ops)
    }

    pub fn set_outline_width(&mut self, width: Emu) -> Result<(), SlideError> {
        self.change_outline("Outline width", |o| o.width = Some(width))
    }

    /// `dash` is a preset name of the file format, such as `solid`, `dash`
    /// or `sysDot`.
    pub fn set_outline_dash(&mut self, dash: &str) -> Result<(), SlideError> {
        self.change_outline("Dashes", |o| o.dash = Some(dash.to_string()))
    }

    /// Gives the selected shapes a shadow, or none.
    pub fn set_shadow(&mut self, shadow: Option<Shadow>) -> Result<(), SlideError> {
        let slide = self.slide_id()?;
        let setting = shadow.map_or(ShadowSetting::Off, ShadowSetting::On);
        let ids = self.drawable_selected().into_iter();
        let ops = ids.map(|id| SlideOp::SetShadow {
            slide,
            shape: id,
            shadow: Some(setting.clone()),
        });
        let ops = ops.collect();
        self.change("Shadow", ops)
    }

    // ---- Groups and lining up ----

    /// Puts the selected shapes in a group, which is then selected.
    pub fn group(&mut self) -> Result<(), SlideError> {
        let slide = self.slide_id()?;
        let ids = self.deck.view.shapes.clone();
        let op = self.deck.pres.group_shapes(slide, &ids)?;
        let made = match &op {
            SlideOp::ReplaceShapes { insert, .. } => insert.iter().map(|x| x.1.id).collect(),
            _ => Vec::new(),
        };
        self.regroup("Group", vec![op], made)
    }

    /// Takes the selected groups apart and selects what was in them.
    pub fn ungroup(&mut self) -> Result<(), SlideError> {
        let slide = self.slide_id()?;
        let (mut ops, mut left) = (Vec::new(), Vec::new());
        for id in self.deck.view.shapes.clone() {
            let s = self.deck.pres.slide(slide).and_then(|s| s.shape(id));
            if s.is_none_or(|s| s.group.is_none()) {
                left.push(id);
                continue;
            }
            let op = if ops.is_empty() {
                self.deck.pres.ungroup_shape(slide, id)?
            } else {
                // Several at once: each is worked out on the slide the one
                // before leaves, so its place in the drawing order is right.
                let mut after = self.deck.pres.clone();
                for op in &ops {
                    ed_model::history::Document::apply(&mut after, op)?;
                }
                after.ungroup_shape(slide, id)?
            };
            if let SlideOp::ReplaceShapes { insert, .. } = &op {
                left.extend(insert.iter().map(|x| x.1.id));
            }
            ops.push(op);
        }
        self.regroup("Ungroup", ops, left)
    }

    fn regroup(
        &mut self,
        label: &str,
        ops: Vec<SlideOp>,
        select: Vec<ShapeId>,
    ) -> Result<(), SlideError> {
        self.history.end_merge();
        let r = self.edit(label, None, ops, |_, v| View {
            shapes: select,
            text: None,
            ..v.clone()
        });
        self.reset_typing();
        r
    }

    /// Whether Group would work on what is selected.
    pub fn can_group(&self) -> bool {
        let Some(s) = self.deck.view.slide.and_then(|s| self.deck.pres.slide(s)) else {
            return false;
        };
        let ids = &self.deck.view.shapes;
        ids.len() > 1
            && ids.iter().all(|id| {
                s.shape(*id)
                    .is_some_and(|x| x.placeholder.is_none() && x.table().is_none())
            })
    }

    pub fn can_ungroup(&self) -> bool {
        let slide = self.deck.view.slide.and_then(|s| self.deck.pres.slide(s));
        slide.is_some_and(|s| {
            let ids = &self.deck.view.shapes;
            ids.iter()
                .any(|id| s.shape(*id).is_some_and(|x| x.group.is_some()))
        })
    }

    /// Lines the selected shapes up with each other, or a single one with
    /// the slide.
    pub fn align_selected(&mut self, how: AlignShapes) -> Result<(), SlideError> {
        let (slide, ids) = (self.slide_id()?, self.deck.view.shapes.clone());
        let within = if ids.len() > 1 {
            ArrangeIn::Selection
        } else {
            ArrangeIn::Slide
        };
        let ops = self.deck.pres.align_shapes(slide, &ids, how, within)?;
        self.change("Align", ops)
    }

    /// Makes the gaps between the selected shapes equal: between the outer
    /// ones, or across the slide for two.
    pub fn distribute_selected(&mut self, axis: Axis) -> Result<(), SlideError> {
        let (slide, ids) = (self.slide_id()?, self.deck.view.shapes.clone());
        let within = if ids.len() > 2 {
            ArrangeIn::Selection
        } else {
            ArrangeIn::Slide
        };
        let ops = self
            .deck
            .pres
            .distribute_shapes(slide, &ids, axis, within)?;
        self.change("Distribute", ops)
    }

    // ---- Slides ----

    /// The slides a command is for: the current one, or all.
    fn slides_for(&self, all: bool) -> Vec<SlideId> {
        if all {
            self.deck.pres.slide_ids().to_vec()
        } else {
            self.deck.view.slide.into_iter().collect()
        }
    }

    /// A plain background; `None` goes back to the layout's.
    pub fn set_background(&mut self, color: Option<Color>, all: bool) -> Result<(), SlideError> {
        let background = color.map_or(Background::Inherit, Background::Solid);
        let ids = self.slides_for(all).into_iter();
        let ops = ids.map(|slide| SlideOp::SetBackground {
            slide,
            background: background.clone(),
        });
        let ops = ops.collect();
        self.change("Background", ops)
    }

    /// A gradient or picture (already in the media) behind the slide.
    pub fn fill_background(&mut self, detail: FillDetail, all: bool) -> Result<(), SlideError> {
        let ids = self.slides_for(all).into_iter();
        let ops = ids.map(|slide| SlideOp::fill_background(slide, detail.clone()));
        let ops = ops.collect();
        self.change("Background", ops)
    }

    pub(crate) fn change_theme(
        &mut self,
        label: &str,
        change: impl Fn(&mut Theme),
    ) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        for (id, m) in &self.deck.pres.masters {
            let mut theme = m.theme.clone();
            change(&mut theme);
            ops.push(SlideOp::SetTheme {
                master: *id,
                theme: Box::new(theme),
            });
        }
        self.change(label, ops)
    }

    /// What the current slide's theme has of the built-in ones.
    pub fn built_in(&self) -> Built {
        let pres = &self.deck.pres;
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let Some((t, _)) = pres.colors(slide) else {
            return Built::default();
        };
        let colors = COLOR_THEMES
            .iter()
            .position(|c| c.1[4..10] == t.colors[4..10]);
        let fonts = (FONT_THEMES.iter())
            .position(|f| (f.1, f.2) == (t.major.latin.as_str(), t.minor.latin.as_str()));
        let same = |x: &(usize, usize)| (Some(x.0), Some(x.1)) == (colors, fonts);
        Built {
            theme: THEMES.iter().position(same),
            colors,
            fonts,
        }
    }

    /// Gives every slide the colours and fonts of [`THEMES`] at `index`.
    pub fn set_built_in(&mut self, index: usize) -> Result<(), SlideError> {
        let Some((colors, fonts)) = THEMES.get(index) else {
            return Ok(());
        };
        let (color_name, colors) = &COLOR_THEMES[*colors];
        let (font_name, major, minor) = FONT_THEMES[*fonts];
        self.change_theme("Theme", |t| {
            (t.colors, t.color_name) = (*colors, color_name.to_string());
            t.major.latin = major.to_string();
            t.minor.latin = minor.to_string();
            t.font_name = font_name.to_string();
        })
    }

    /// Gives every slide the colours of [`COLOR_THEMES`] at `index`.
    pub fn set_color_theme(&mut self, index: usize) -> Result<(), SlideError> {
        let Some((name, colors)) = COLOR_THEMES.get(index) else {
            return Ok(());
        };
        self.change_theme("Theme Colors", |t| {
            (t.colors, t.color_name) = (*colors, name.to_string());
        })
    }

    /// Gives every slide the fonts of [`FONT_THEMES`] at `index`. Fonts for
    /// other scripts, such as Devanagari, stay.
    pub fn set_font_theme(&mut self, index: usize) -> Result<(), SlideError> {
        let Some((name, major, minor)) = FONT_THEMES.get(index) else {
            return Ok(());
        };
        let nepali = [major, minor].map(|name| self.renderer.has_devanagari(name));
        self.change_theme("Theme Fonts", |t| {
            t.major.latin = major.to_string();
            t.minor.latin = minor.to_string();
            // Else the fonts for Nepali stay.
            if nepali[0] {
                t.major.cs = major.to_string();
            }
            if nepali[1] {
                t.minor.cs = minor.to_string();
            }
            t.font_name = name.to_string();
        })
    }

    /// The current slide's speaker notes.
    pub fn notes(&self) -> &str {
        let slide = self.deck.view.slide.and_then(|s| self.deck.pres.slide(s));
        slide.and_then(|s| s.notes.as_deref()).unwrap_or("")
    }

    /// Changes the current slide's notes; typing in a row is one undo step.
    pub fn set_notes(&mut self, text: &str) -> Result<(), SlideError> {
        if text == self.notes() {
            return Ok(());
        }
        let op = SlideOp::SetNotes {
            slide: self.slide_id()?,
            notes: Some(text.to_string()),
        };
        self.edit("Notes", Some(NOTES), vec![op], |_, v| v.clone())
    }

    /// The current slide's transition.
    pub fn transition(&self) -> Option<&Transition> {
        let slide = self.deck.pres.slide(self.deck.view.slide?)?;
        slide.transition.as_ref()
    }

    pub fn set_transition(&mut self, t: Option<Transition>, all: bool) -> Result<(), SlideError> {
        let ids = self.slides_for(all).into_iter();
        let ops = ids.map(|slide| SlideOp::SetTransition {
            slide,
            transition: t.clone(),
        });
        let ops = ops.collect();
        self.change("Transition", ops)
    }
}
