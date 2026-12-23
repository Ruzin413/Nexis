//! Commands of the Review tab of a presentation, and what it shows.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideReviewCommand {
    NewComment,
    /// The chosen comment with its replies.
    DeleteComment,
    /// To the comment before (`true`) or after the chosen one.
    GoToComment {
        back: bool,
    },
    /// Opens the spelling beside the slide, or goes to the next mistake.
    Spelling,
    /// The rules, corrections and words of the user.
    Proofing,
    /// Other words for the one at the caret.
    Thesaurus,
    /// Asks which language the chosen text is in.
    Language,
    /// Opens or closes the pane that compares with another file.
    Compare,
    /// Opens a pane beside the slide, or closes it.
    Pane(SlideReviewPane),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideReviewPane {
    Comments,
    Accessibility,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideReviewState {
    pub pane: Option<SlideReviewPane>,
    /// The spelling is open beside the slide.
    pub spelling: bool,
    /// Text is chosen that a language can be said of.
    pub language: bool,
    /// The presentation has comments.
    pub comments: bool,
    /// One of them is chosen.
    pub chosen: bool,
}
