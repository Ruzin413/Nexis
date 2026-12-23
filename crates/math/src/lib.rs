//! Equations: a tree, the ways to write it (the markup of Office files, the
//! linear form that one types, LaTeX), its layout after the rules of TeX with
//! the `MATH` table of a font, and editing with a caret. Nothing here draws or
//! knows a window.
//!
//! ```text
//! let row = ed_math::from_linear("x=(-b±√(b^2-4ac))/2a");
//! let laid = ed_math::layout(&row, &settings);
//! let markup = ed_math::write(&row, "");
//! ```

mod edit;
mod font;
mod latex;
mod layout;
mod letters;
mod linear;
mod omml;
mod place;
mod ready;
mod symbols;
mod tree;
mod xml;

pub use edit::{Change, Editor, Move, Table};
pub use font::{FontError, MathFont};
pub use latex::{from_latex, is_latex, to_latex};
pub use layout::{Layout, RowBox, Rule, Run, Settings, Shaped, Step, Stroke, Words, layout};
pub use letters::styled;
pub use linear::{from_linear, to_linear};
pub use omml::{Display, NAMESPACE, read, read_display, write, write_display};
pub use place::{Place, length, row_at};
pub use ready::{EQUATIONS, Group, Ready, STRUCTURES};
pub use symbols::{linear_symbol, name_of, symbols};
pub use tree::*;

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum Error {
    #[error("the markup of the equation is damaged: {0}")]
    Xml(String),
    #[error("the equation is too large")]
    TooLarge,
    #[error("this is not an equation")]
    NotMath,
}
