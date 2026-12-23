//! What the Home tab does with the text of slides besides the formats that
//! all programs have.

use super::TextCase;
use crate::colors::Paint;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlideHomeCommand {
    Case(TextCase),
    /// Leaves letters as their place has them.
    Clear,
    /// 0xRRGGBB
    Highlight(Option<u32>),
    /// Above the line, or else below it.
    Raise(bool),
    /// Hundredths of a point between letters.
    LetterSpacing(i32),
    AskLetterSpacing,
    /// Where text stands in its box.
    Anchor(SlideAnchor),
    Direction(SlideTextTurn),
    Columns(u32),
    AskColumns,
    AskParagraph,
    SelectAll,
    /// Opens or closes the list of the shapes by name.
    SelectionPane,
    /// The color inside the selected shapes, of their line and of the text.
    Fill(Paint),
    Outline(Paint),
    Color(Paint),
    /// Asks for pictures to make a new presentation of.
    Album,
    /// Opens or closes the pane that takes slides from other files.
    Reuse,
    /// Opens or closes the pane with everything about the shape.
    FormatPane,
    /// Opens it at the size and the place.
    SizePane,
    /// Row and column of the gallery of shape styles.
    Look(usize, usize),
    /// One step to the front, or to the back.
    Step(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideAnchor {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlideTextTurn {
    #[default]
    Across,
    /// Lines run from top to bottom.
    Down,
    /// Lines run from bottom to top.
    Up,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlideHomeState {
    /// There is a text whose box can be changed.
    pub text: bool,
    /// The text is that of a table's cells.
    pub in_cells: bool,
    /// Above the line or below it.
    pub raised: Option<bool>,
    /// 0xRRGGBB
    pub highlight: Option<u32>,
    /// Hundredths of a point.
    pub letter_spacing: i32,
    pub anchor: Option<SlideAnchor>,
    pub direction: Option<SlideTextTurn>,
    pub columns: u32,
    /// The place in the gallery of shape styles, if it is one of them.
    pub look: Option<(usize, usize)>,
    /// A shape is selected that can have one of the styles.
    pub can_style: bool,
}
