//! Commands of the Data tab of a spreadsheet.

use ed_grid::SheetView;
use ed_grid::table_number::Clear;
use ed_model::sheet::Turn;
use ed_ui::actions::{CellStyleShown, ClearChoice, DataCommand, LookCommand, LookState};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: DataCommand, cx: &mut Context<SheetPane>) {
    pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    pane.sheet.update(cx, |s, cx| match command {
        DataCommand::AdvancedFilter => s.open_advanced_filter(cx),
        DataCommand::FlashFill => s.flash_fill(cx),
        DataCommand::TextToColumns => s.open_split(cx),
        DataCommand::RemoveDuplicates => s.open_repeats(cx),
        DataCommand::GoalSeek => s.open_goal_seek(cx),
        DataCommand::Group => s.group_lines(true, cx),
        DataCommand::Ungroup => s.group_lines(false, cx),
        DataCommand::ClearGroups => s.clear_outline(cx),
        DataCommand::Subtotal => s.open_subtotals(cx),
        DataCommand::ShowDetail => s.fold_here(false, cx),
        DataCommand::HideDetail => s.fold_here(true, cx),
        DataCommand::Look(command) => look(s, command, cx),
    });
}

fn look(s: &mut SheetView, command: LookCommand, cx: &mut Context<SheetView>) {
    use LookCommand as L;
    match command {
        L::Decimals(more) => s.step_decimals(more, cx),
        L::Comma => s.comma_style(cx),
        L::Accounting { sign, lakhs } => s.accounting(sign, lakhs, cx),
        L::Clear(what) => s.clear(
            match what {
                ClearChoice::All => Clear::All,
                ClearChoice::Formats => Clear::Looks,
                ClearChoice::Contents => Clear::Contents,
                ClearChoice::Notes => Clear::Notes,
                ClearChoice::Links => Clear::Links,
            },
            cx,
        ),
        L::Turn(Some(degrees)) => s.turn_text(Turn::degrees(degrees.into()), cx),
        L::Turn(None) => s.turn_text(Turn::Stacked, cx),
        L::CellStyle(name) => s.put_cell_style(&name, cx),
        L::FormatCells(page) => s.open_format_cells(page as usize, cx),
    }
}

/// What the buttons for the look of cells show.
pub(super) fn look_state(s: &SheetView) -> LookState {
    let style = s.selection_info().style;
    let own = &s.book().workbook().cell_styles;
    let styles = s.cell_styles().into_iter().map(|n| CellStyleShown {
        own: own.iter().any(|o| o.name == n.name),
        name: n.name.to_string(),
        fill: n.style.fill_color.filter(|_| n.sets.fill),
        color: n.style.font_color.filter(|_| n.sets.font),
        bold: n.style.bold,
    });
    LookState {
        turned: style.turn != Turn::Level,
        turn: match style.turn {
            Turn::Degrees(d) => Some(d),
            _ => None,
        },
        style: style.cell_style.as_deref().unwrap_or("Normal").to_owned(),
        styles: std::sync::Arc::new(styles.collect()),
    }
}
