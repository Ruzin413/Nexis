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
    /// The presentation has comments.
    pub comments: bool,
    /// One of them is chosen.
    pub chosen: bool,
}
