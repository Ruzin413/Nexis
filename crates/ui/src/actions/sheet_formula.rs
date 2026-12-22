//! Commands of the Formulas tab of a spreadsheet.

use gpui::SharedString;

#[derive(Clone, Debug, PartialEq)]
pub enum FormulaCommand {
    /// Opens the search for a function, or the arguments of this one.
    Function(Option<&'static str>),
    /// Proposes a total with this function, such as `AVERAGE`.
    Total(&'static str),
    DefineName,
    /// Puts text into the formula, or begins one with it.
    Insert(SharedString),
    NamesFromSelection,
    TracePrecedents,
    TraceDependents,
    RemoveArrows,
    ShowFormulas,
    CheckErrors,
    Evaluate,
    /// Shows the Watch Window, or closes it.
    Watch,
    CalculateByHand(bool),
    CalculateNow,
    CalculateSheet,
    CalculateAll,
}

/// What the Formulas tab shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormulasState {
    pub shows_formulas: bool,
    /// Arrows of a trace are drawn.
    pub arrows: bool,
    /// The Watch Window is open.
    pub watches: bool,
    pub by_hand: bool,
    /// Something changed since the last calculation by hand.
    pub stale: bool,
    /// Names that a formula here can use.
    pub names: Vec<SharedString>,
    pub library: FunctionLibrary,
    /// The functions used last, with what they do.
    pub recent: Vec<(&'static str, &'static str)>,
}

/// The functions of one kind: each a name and what it does.
#[derive(Clone, Debug)]
pub struct FunctionShelf {
    pub name: &'static str,
    pub functions: Vec<(&'static str, &'static str)>,
}

/// All functions by kind. There is one list for as long as the app runs.
#[derive(Clone, Copy, Debug, Default)]
pub struct FunctionLibrary(pub &'static [FunctionShelf]);

impl PartialEq for FunctionLibrary {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}
