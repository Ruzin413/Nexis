//! Fancy Text: letters painted with more than one color, and text bent into
//! a form.

use ed_shapes::Adjust;

use super::{FillDetail, Gradient, Outline, ShadowSetting};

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

/// How letters look besides their color.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct LetterLook {
    /// Instead of the color.
    pub fill: Option<LetterFill>,
    pub outline: Option<Outline>,
    pub shadow: Option<ShadowSetting>,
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
