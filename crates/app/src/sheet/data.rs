//! Commands of the Data tab of a spreadsheet.

use ed_grid::SheetView;
use ed_grid::table_number::Clear;
use ed_model::sheet::Turn;
use ed_ui::actions::{CellStyleShown, ClearChoice, DataCommand, LookCommand, LookState};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: DataCommand, cx: &mut Context<SheetPane>) {
    pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    if command == DataCommand::ImportText {
        return choose_text(pane, cx);
    }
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
        DataCommand::ImportText => {}
        DataCommand::Consolidate => s.open_consolidate(cx),
        DataCommand::Scenarios => s.open_scenarios(cx),
        DataCommand::DataTable => s.open_data_table(cx),
        DataCommand::Forecast => s.open_forecast(cx),
    });
}

fn choose_text(pane: &mut SheetPane, cx: &mut Context<SheetPane>) {
    let chosen = ed_ui::outside::pick(
        gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        },
        cx,
    );
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Some(paths) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let read = cx.background_executor().spawn(async move {
            let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
            if size > ed_grid::table_import::MAX_FILE {
                return Err(format!(
                    "it is larger than {} MB",
                    ed_grid::table_import::MAX_FILE >> 20
                ));
            }
            std::fs::read(&path).map_err(|e| e.to_string())
        });
        let bytes = read.await;
        let _ = sheet.update(cx, |s, cx| match bytes {
            Ok(bytes) => s.open_import(&name, bytes.into(), cx),
            Err(why) => s.say(&format!("{name} could not be read: {why}"), cx),
        });
    })
    .detach();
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
