//! Comments, tracked changes and proofing, on the Review tab.

/// How tracked changes show on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowMarkup {
    /// In colour, deleted text struck out.
    #[default]
    All,
    /// As if accepted, with a bar beside what changed.
    Simple,
    /// As if accepted.
    Final,
    /// As before the changes.
    Original,
}

impl ShowMarkup {
    pub const ALL: [(ShowMarkup, &str, &str); 4] = [
        (
            ShowMarkup::All,
            "All Markup",
            "Every change in the colour of the person who made it.",
        ),
        (
            ShowMarkup::Simple,
            "Simple Markup",
            "The new text, with a bar beside the lines that changed.",
        ),
        (
            ShowMarkup::Final,
            "No Markup",
            "The text as it is when all changes are accepted.",
        ),
        (
            ShowMarkup::Original,
            "Original",
            "The text as it was before all changes.",
        ),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|m| m.0 == self).map_or("", |m| m.1)
    }
}

/// What a protected document still allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restrict {
    Reading,
    Comments,
    Tracked,
    Forms,
}

/// What another file is to the open document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareWith {
    Older,
    Newer,
    /// The same document with the changes of somebody else.
    Combine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewCommand {
    ToggleTracking,
    /// The change at the caret or the changes in the selection.
    Accept,
    Reject,
    AcceptAll,
    RejectAll,
    /// All but the changes of the people and kinds that do not show.
    AcceptShown,
    RejectShown,
    NextChange,
    PreviousChange,
    NewComment,
    NextComment,
    PreviousComment,
    /// The comment the caret is in.
    DeleteComment,
    DeleteResolved,
    DeleteAllComments,
    WordCount,
    Show(ShowMarkup),
    /// Whether inserted and deleted text shows as such.
    ToggleText,
    /// Whether changed formatting shows as such.
    ToggleFormatting,
    ToggleComments,
    /// Shows or hides the list of all changes and comments.
    Pane,
    /// Shows or hides what makes the document hard to use for some people.
    Access,
    /// Asks for a password and allows only this; `None` ends it.
    Protect(Option<Restrict>),
}

/// What the Review tab shows as chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewState {
    pub show: ShowMarkup,
    pub text: bool,
    pub formatting: bool,
    pub comments: bool,
    /// Some people's changes do not show.
    pub without: bool,
    pub pane: bool,
    /// The list of problems with accessibility is open.
    pub access: bool,
    /// The protection in force.
    pub protected: Option<Restrict>,
}

impl Default for ReviewState {
    fn default() -> Self {
        ReviewState {
            show: ShowMarkup::All,
            text: true,
            formatting: true,
            comments: true,
            without: false,
            pane: false,
            access: false,
            protected: None,
        }
    }
}

impl ReviewState {
    /// Not all changes are marked, by the choice of the person reading.
    pub fn some_hidden(&self) -> bool {
        !self.text || !self.formatting || self.without
    }
}
