//! Commands of the View tab of a presentation.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideViewCommand {
    /// In percent; `None` shows the whole slide, whatever the window's size.
    Zoom(Option<u16>),
    /// The next round number up or down.
    ZoomStep(bool),
    Ruler,
    /// The slides as they are, or without colors.
    Tones(SlideTones),
    /// The slide show in a window of its own.
    Reading,
    /// The slide on a page, with its notes below it.
    NotesPage,
    /// Titles and text as a list, instead of small slides.
    Outline,
    /// Only the titles in it, or all text.
    OutlineTitles,
    Master(MasterCommand),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlideTones {
    #[default]
    Color,
    Gray,
    /// Black lines and letters on white, without any gray but in pictures.
    Pure,
}

/// The Slide Master view: about the layout or master shown there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterCommand {
    Open,
    Close,
    InsertLayout,
    Duplicate,
    /// Asks for the name.
    Rename,
    Delete,
    Placeholder(PlaceKind),
    Title,
    Footers,
    HideShapes,
}

/// What a placeholder is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    Content,
    Text,
    Picture,
    Chart,
    Table,
    Media,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlideViewState {
    /// In percent.
    pub zoom: u16,
    /// The whole slide is shown, at whatever size that takes.
    pub fit: bool,
    pub ruler: bool,
    pub notes_page: bool,
    pub outline: bool,
    pub titles_only: bool,
    pub tones: SlideTones,
    /// While the Slide Master view is open.
    pub master: Option<SlideMasterState>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlideMasterState {
    /// The master is shown, not one of its layouts.
    pub master: bool,
    pub can_delete: bool,
    pub title: bool,
    pub footers: bool,
    pub hidden_shapes: bool,
}
