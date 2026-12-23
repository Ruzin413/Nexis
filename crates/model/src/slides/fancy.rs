//! Fancy Text: letters painted with more than one color, and text bent into
//! a form.

use ed_shapes::Adjust;

use super::{Emu, FillDetail, Gradient, Outline, ShadowSetting};
use crate::doc::Color;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LetterFill {
    /// Only the outline of the letters shows.
    None,
    Gradient(Gradient),
}

impl LetterFill {
    pub fn detail(&self) -> Option<FillDetail> {
        match self {
            LetterFill::None => None,
            LetterFill::Gradient(g) => Some(FillDetail::Gradient(g.clone())),
        }
    }
}

/// Light around letters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Glow {
    pub color: Color,
    /// Opacity, 0 to 100,000.
    pub alpha: u32,
    pub radius: Emu,
}

/// Letters mirrored below themselves, as on wet ground.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reflection {
    pub blur: Emu,
    pub distance: Emu,
    /// Opacity where it starts, 0 to 100,000; at its end it is `end_alpha`.
    pub alpha: u32,
    pub end_alpha: u32,
    /// The share of the height that is seen, 0 to 100,000.
    pub size: u32,
}

/// How letters look besides their color.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct LetterLook {
    /// Instead of the color.
    pub fill: Option<LetterFill>,
    pub outline: Option<Outline>,
    pub shadow: Option<ShadowSetting>,
    /// Only Word files keep these two so far.
    pub glow: Option<Glow>,
    pub reflection: Option<Reflection>,
}

impl LetterLook {
    pub fn is_plain(&self) -> bool {
        *self == LetterLook::default()
    }
}

/// The form text is bent into, by its name in the file (`textArchUp`), and
/// the values that change it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Warp {
    pub name: String,
    pub adjusts: Vec<Adjust>,
}

impl Warp {
    pub fn new(name: &str) -> Self {
        Warp {
            name: name.into(),
            adjusts: Vec::new(),
        }
    }
}
