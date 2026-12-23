//! Notes, contents and other references, on the References tab, and what
//! the Insert tab has of them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefsCommand {
    Footnote,
    Endnote,
    /// Asks how notes are numbered.
    NoteNumbers,
    NextFootnote,
    PreviousFootnote,
    NextEndnote,
    PreviousEndnote,
    /// Puts a table of contents at the caret.
    Contents,
    /// Works out again what contents tables and references show.
    UpdateFields,
    /// Opens the list of bookmarks, which can name the selection.
    Bookmark,
    /// Asks for a place in the document to refer to.
    CrossReference,
    DateTime,
    Symbol(char),
    /// Asks for the caption of what is selected.
    Caption,
    /// Asks which captions to list, and puts the table at the caret.
    Figures,
    /// Asks what the index is to list for the selected words.
    MarkEntry,
    /// Puts the piece of text with this place in [`QuickParts`].
    QuickPart(usize),
    /// Asks for a name to keep the selected text under.
    SavePart,
    /// Lists the pieces, to rename or delete them.
    Parts,
    /// Shows the title, the author and so on of the document, by the place
    /// in [`PROPERTIES`].
    Property(usize),
    /// Asks which source to cite, or for a new one.
    Citation,
    /// Lists the sources, to change them.
    Sources,
    /// How sources are written: APA, MLA or Chicago.
    CiteStyle(usize),
    Bibliography,
    /// Puts the index at the caret.
    Index,
    /// Asks how the selected law or judgment is listed.
    MarkCitation,
    /// Asks which authorities to list, and puts the tables at the caret.
    Authorities,
    /// Shows the paragraph in the table of contents on this level, from 1,
    /// or not at all.
    AddText(Option<u8>),
}

/// What [`RefsCommand::Property`] can show.
pub const PROPERTIES: [&str; 8] = [
    "Title", "Subject", "Author", "Company", "Manager", "Keywords", "Category", "Comments",
];

/// The names of the pieces of text that are kept, from A to Z.
#[derive(Clone, Debug, Default)]
pub struct QuickParts(pub Vec<String>);

impl gpui::Global for QuickParts {}
