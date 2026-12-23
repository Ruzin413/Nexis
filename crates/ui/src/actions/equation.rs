//! Equations, the same in documents, slides and sheets.

/// What the button and the tab for equations do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquationCommand {
    /// A new one, made of the selected text if there is any.
    New,
    /// One of [`ed_math::EQUATIONS`], by its place.
    Ready(usize),
    /// One of [`ed_math::STRUCTURES`]: the group, and the place in it.
    Structure(usize, usize),
    Symbol(char),
    /// Rows and columns of the matrix, or the lines, around the caret.
    Table(ed_math::Table),
    /// On a line of its own, or in the text.
    Display(bool),
    Align(ed_math::Align),
    /// Built up, or in one line as it is typed.
    Built(bool),
    /// Words instead of signs.
    Words,
    CopyLatex,
    Delete,
}

/// The equation that the caret is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquationState {
    /// Nothing is in it yet.
    pub empty: bool,
    pub display: bool,
    /// It could stand on a line of its own.
    pub alone: bool,
    /// The program can put one on a line of its own or in the text.
    pub places: bool,
    pub align: ed_math::Align,
    /// The caret is in a matrix or in lines below each other.
    pub table: bool,
    pub words: bool,
}
