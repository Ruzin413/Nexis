//! Connects the spreadsheet view to the window's buttons and status bar.

use ed_grid::format::general_number;
use ed_grid::{Book, SelectionInfo, SheetView};
use ed_ui::actions::{AutoSum, Bold, Copy, Cut, EditState, Italic, Paste, Percent, Redo, Undo};
use gpui::{App, Context, Entity, FocusHandle, Focusable, Window, div, prelude::*};

/// The sheet, answering the commands the ribbon and title strip send.
pub struct SheetPane {
    sheet: Entity<SheetView>,
}

impl SheetPane {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let sheet = cx.new(|cx| SheetView::new(Book::new(), cx));
        cx.observe(&sheet, |_, _, cx| cx.notify()).detach();
        Self { sheet }
    }

    pub fn view(&self) -> Entity<SheetView> {
        self.sheet.clone()
    }

    pub fn edit_state(&self, cx: &App) -> EditState {
        let info = self.sheet.read(cx).selection_info();
        EditState {
            can_undo: info.can_undo,
            can_redo: info.can_redo,
            has_selection: true,
            words: None,
        }
    }

    pub fn status(&self, cx: &App) -> String {
        status_text(&self.sheet.read(cx).selection_info())
    }
}

/// `Ready`, with average, count and sum when several cells are selected.
fn status_text(info: &SelectionInfo) -> String {
    let mut text = String::from(if info.editing { "Edit" } else { "Ready" });
    let single = info.rect.rows() == 1 && info.rect.cols() == 1;
    if single {
        return text;
    }
    let stats = &info.stats;
    let number = |n| general_number(n, 11).unwrap_or_default();
    if let Some(average) = stats.average {
        text += &format!("    Average: {}", number(average));
    }
    if stats.count > 0 {
        text += &format!("    Count: {}", stats.count);
    }
    if stats.numbers > 0 {
        text += &format!("    Sum: {}", number(stats.sum));
    }
    text
}

impl Focusable for SheetPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.sheet.focus_handle(cx)
    }
}

impl Render for SheetPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        macro_rules! forward {
            ($root:expr, $($action:ty => $call:expr),* $(,)?) => {
                $root$(.on_action({
                    let sheet = self.sheet.clone();
                    move |_: &$action, _: &mut Window, cx: &mut App| sheet.update(cx, $call)
                }))*
            };
        }
        forward!(div().size_full(),
            Undo => |s, cx| s.undo(cx),
            Redo => |s, cx| s.redo(cx),
            Cut => |s, cx| s.cut(cx),
            Copy => |s, cx| s.copy(cx),
            Paste => |s, cx| s.paste(cx),
            Bold => |s, cx| s.toggle_bold(cx),
            Italic => |s, cx| s.toggle_italic(cx),
            Percent => |s, cx| s.set_number_format("0%", cx),
            AutoSum => |s, cx| s.auto_sum(cx),
        )
        .child(self.sheet.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_grid::nav::Rect;
    use ed_model::sheet::CellRef;

    #[test]
    fn status_shows_totals_only_for_ranges() {
        let at = |row, col| CellRef { row, col };
        let mut book = Book::new();
        for (row, text) in [(0, "10"), (1, "20"), (2, "note")] {
            book.enter(0, at(row, 0), text).unwrap();
        }
        let info = |rect: Rect| SelectionInfo {
            sheet: 0,
            sheet_name: "Sheet1".into(),
            name: rect.name(),
            active: rect.top_left(),
            rect,
            stats: book.stats(0, rect),
            bold: false,
            italic: false,
            number_format: String::new(),
            editing: false,
            can_undo: false,
            can_redo: false,
        };
        assert_eq!(status_text(&info(Rect::cell(at(0, 0)))), "Ready");
        assert_eq!(
            status_text(&info(Rect::spanning(at(0, 0), at(2, 0)))),
            "Ready    Average: 15    Count: 3    Sum: 30"
        );
    }
}
