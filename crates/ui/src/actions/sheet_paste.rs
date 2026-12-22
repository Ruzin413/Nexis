//! Ways to paste cells, and the format painter.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPasteCommand {
    Formulas,
    Values,
    Formats,
    /// Rows become columns.
    Transposed,
    /// Formulas that show the copied cells.
    Link,
    /// Opens the dialog with every way.
    Ask,
    /// The next cells selected get the format of these. Again: no longer.
    Painter,
}
