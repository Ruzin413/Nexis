//! Lines and text of cells beyond the usual ones: across the cell, double
//! under its text, and small letters above or below the line.

use super::Border;

/// The line under the text of an underlined cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum UnderlineKind {
    #[default]
    Single,
    Double,
    /// Lower, and as wide as the cell under a number.
    Accounting,
    DoubleAccounting,
}

impl UnderlineKind {
    pub fn is_double(self) -> bool {
        matches!(
            self,
            UnderlineKind::Double | UnderlineKind::DoubleAccounting
        )
    }

    pub fn is_accounting(self) -> bool {
        matches!(
            self,
            UnderlineKind::Accounting | UnderlineKind::DoubleAccounting
        )
    }
}

/// Small letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Script {
    #[default]
    Normal,
    Super,
    Sub,
}

impl Script {
    /// How large the letters are.
    pub fn scale(self) -> f32 {
        match self {
            Script::Normal => 1.0,
            Script::Super | Script::Sub => 0.66,
        }
    }

    /// How far below their line the letters stand, in font sizes.
    pub fn drop(self) -> f32 {
        match self {
            Script::Normal => 0.0,
            Script::Super => -0.32,
            Script::Sub => 0.12,
        }
    }
}

/// Lines from corner to corner; both look the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Diagonal {
    pub border: Border,
    /// From the bottom left to the top right corner.
    pub up: bool,
    /// From the top left to the bottom right corner.
    pub down: bool,
}
