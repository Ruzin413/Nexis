//! The Mailings tab: one text for many people.

use gpui::SharedString;

/// What the document becomes, in the order of [`MAIL_KINDS`].
pub const MAIL_KINDS: [(&str, &str, &str); 5] = [
    (
        "Letters",
        "file-text",
        "A letter to each person, on pages of its own.",
    ),
    (
        "E-mail Texts",
        "mail",
        "A text for each person, to copy into your mail program. Nexis sends nothing.",
    ),
    ("Envelopes", "mail", "An envelope for each person."),
    (
        "Labels",
        "tag",
        "A sheet of labels, each with another address.",
    ),
    (
        "Directory",
        "list",
        "All people one below the other, such as a list of members.",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailCommand {
    /// Asks for an address, and prints or adds one envelope.
    Envelope,
    /// Asks for the words on a sheet of labels.
    Labels,
    /// By its place in [`MAIL_KINDS`]; `None`: a normal document again.
    Kind(Option<usize>),
    /// The tab was opened.
    Show,
    /// Asks for an Excel or CSV file.
    OpenList,
    /// Begins a list that is typed here.
    TypeList,
    /// Shows or hides the people beside the page.
    People,
    /// Reads the file with the people again.
    Reload,
    Shade,
    Address,
    Greeting,
    /// The column with this place in the list, as in [`MailColumns`].
    Field(usize),
    /// Asks for If ... Then ... Else, or changes the one at the caret.
    If,
    /// The next person goes on in the same letter.
    NextPerson,
    NextIf,
    SkipIf,
    /// The number of the person among all.
    Number,
    Match,
    UpdateLabels,
    Preview,
    First,
    Previous,
    Next,
    Last,
    /// Asks whom to look for.
    Find,
    Check,
    /// One document with everybody.
    Finish,
    Print,
}

/// What the Mailings tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MailState {
    /// By its place in [`MAIL_KINDS`]; `None`: no mail merge.
    pub kind: Option<usize>,
    /// People are there to be used.
    pub list: bool,
    /// The one shown, from 1, and how many there are.
    pub at: usize,
    pub count: usize,
    pub preview: bool,
    pub shade: bool,
    pub pane: bool,
    /// The document is a sheet of labels.
    pub labels: bool,
}

/// The columns of the list of people.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MailColumns(pub std::rc::Rc<Vec<SharedString>>);
