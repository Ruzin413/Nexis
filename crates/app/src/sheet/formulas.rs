//! Commands of the Formulas tab of a spreadsheet.

use std::sync::OnceLock;

use ed_grid::SheetView;
use ed_ui::actions::{FormulaCommand, FormulasState, FunctionLibrary, FunctionShelf};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: FormulaCommand, cx: &mut Context<SheetPane>) {
    use FormulaCommand as C;
    pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    pane.sheet.update(cx, |s, cx| match command {
        C::Function(name) => s.insert_function(name, cx),
        C::Total(function) => s.auto_total(function, cx),
        C::DefineName => s.define_name(cx),
        C::Insert(text) => s.insert_in_formula(&text, cx),
        C::NamesFromSelection => s.open_names_from_labels(cx),
        C::TracePrecedents => s.trace(true, cx),
        C::TraceDependents => s.trace(false, cx),
        C::RemoveArrows => s.remove_arrows(cx),
        C::ShowFormulas => s.toggle_formulas(cx),
        C::CheckErrors => s.check_errors(cx),
        C::Evaluate => s.evaluate_formula(cx),
        C::Watch => s.toggle_watches(cx),
        C::CalculateByHand(by_hand) => s.calculate_by_hand(by_hand, cx),
        C::CalculateNow => s.calculate(false, cx),
        C::CalculateSheet => s.calculate_sheet(cx),
        C::CalculateAll => s.calculate(true, cx),
    });
}

pub(super) fn state(sheet: &SheetView) -> FormulasState {
    let now = sheet.formula_state();
    FormulasState {
        shows_formulas: now.shows_formulas,
        arrows: now.arrows,
        watches: now.watches,
        by_hand: now.by_hand,
        stale: now.stale,
        names: now.names.into_iter().map(Into::into).collect(),
        library: library(),
        recent: ed_grid::recent_functions(),
    }
}

/// What the status bar says of formulas that need something.
pub(super) fn hint(sheet: &SheetView) -> String {
    let book = sheet.book();
    let mut text = String::new();
    if book.is_stale() {
        text += "    Results are waiting: press F9";
    }
    if let Some(at) = book.cycles().first() {
        let sheet = book.sheet(at.sheet as usize);
        let sheet = sheet.map_or("", |s| s.name.as_str());
        let cell = ed_grid::nav::cell_name(ed_model::sheet::CellRef {
            row: at.row,
            col: at.col,
        });
        text += &format!("    {sheet}!{cell} reads its own result");
    }
    text
}

fn library() -> FunctionLibrary {
    static SHELVES: OnceLock<Vec<FunctionShelf>> = OnceLock::new();
    let shelves = SHELVES.get_or_init(|| {
        let shelf = |s: ed_grid::FunctionShelf| FunctionShelf {
            name: s.name,
            functions: s.functions,
        };
        ed_grid::function_shelves().into_iter().map(shelf).collect()
    });
    FunctionLibrary(shelves)
}
