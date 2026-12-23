//! What the tabs of a selected shape or picture do besides what Home has.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlideShapeCommand {
    /// Points.
    Width(f64),
    Height(f64),
    /// Degrees to the right.
    Turn(i32),
    /// Left becomes right, or else top becomes bottom.
    Flip {
        across: bool,
    },
    /// The caret goes into the shape.
    EditText,
    AltText,
    /// Whole again, with the look and in the size of the file.
    ResetPicture,
    /// Another file in the same place.
    ReplacePicture,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlideShapeState {
    /// Width and height in points.
    pub size: Option<(f64, f64)>,
    pub can_turn: bool,
    pub can_group: bool,
    pub can_ungroup: bool,
    /// More than two shapes, between which there can be equal room.
    pub three: bool,
    /// One shape that can have text.
    pub can_type: bool,
    pub one: bool,
}
