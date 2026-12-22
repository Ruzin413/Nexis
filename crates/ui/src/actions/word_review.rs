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
            "Every change in the color of the person who made it.",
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
    /// Goes from one spelling or grammar mistake to the next.
    Spelling,
    /// Other words for the one at the caret.
    Thesaurus,
    /// Reads the text from the caret on, or stops.
    ReadAloud,
    /// Asks which language the selected text is in.
    Language,
    /// Asks what is checked and corrected while typing.
    Proofing,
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
    pub spelling: bool,
    pub reading: bool,
    /// The list of problems with accessibility is open.
    pub access: bool,
    /// How sources are written: APA, MLA or Chicago.
    pub cite_style: usize,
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
            spelling: false,
            reading: false,
            access: false,
            cite_style: 0,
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
