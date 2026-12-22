//! The Slide Show tab.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideShowState {
    /// Custom shows: their ids and names.
    pub shows: Vec<(u32, String)>,
    /// The show goes on by itself where slides have a time.
    pub timings: bool,
    /// Some slide has a time.
    pub timed: bool,
    pub again: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideShowCommand {
    /// Shows this custom show.
    Custom(u32),
    /// Opens the dialog for a new custom show.
    NewCustom,
    EditCustom(u32),
    DeleteCustom(u32),
    /// Opens the dialog for how the show goes.
    SetUp,
    /// Runs the show with a clock, to keep the times.
    Rehearse,
    /// Takes the times of all slides away.
    ClearTimings,
    UseTimings(bool),
    Again(bool),
}
