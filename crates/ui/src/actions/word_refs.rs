//! Notes, contents and other references, on the References tab, and what
//! the Insert tab has of them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefsCommand {
    Footnote,
    Endnote,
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
    /// Puts the index at the caret.
    Index,
}
