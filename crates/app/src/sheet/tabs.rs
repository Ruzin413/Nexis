//! The dialogs for the tabs of the sheets.

use ed_grid::SheetView;
use ed_ui::actions::{SheetTabCommand, SheetTabState};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{App, Context, Entity, SharedString, Window};

use super::SheetPane;

/// Moves or copies the sheet shown.
pub(super) fn open_place(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let view = sheet.read(cx);
    let book = view.book();
    let here = view.shown_sheet();
    let shown = |i: &usize| book.tab(*i).is_shown();
    let shown: Vec<usize> = (0..book.sheet_count()).filter(shown).collect();
    let name = |i: &usize| book.sheet(*i).map(|s| s.name.clone()).unwrap_or_default();
    let title = SharedString::from(format!("Move or Copy {}", name(&here)));
    let mut names: Vec<SharedString> = shown.iter().map(|i| name(i).into()).collect();
    names.push("(at the end)".into());
    // The place after the next sheet: the smallest move there is.
    let at = shown.iter().position(|i| *i == here).unwrap_or(0);
    let chosen = (at + 2).min(shown.len());
    let count = book.sheet_count();
    let done = sheet.clone();
    Dialog::new(title)
        .width(360.)
        .rows([
            Row::heading("Before sheet"),
            Row::wide(Input::list("before", names, chosen, 200.)),
            Row::wide(Input::check("copy", "Create a copy", false)),
        ])
        .on_ok(move |form, _, cx| {
            let to = form.chosen("before").unwrap_or(chosen);
            let before = shown.get(to).copied().unwrap_or(count);
            let copy = form.is_on("copy");
            done.update(cx, |v, cx| v.place_sheet(before, copy, cx));
            Ok(())
        })
        .open(window, cx);
}

/// Shows sheets again that are hidden.
pub(super) fn open_hidden(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let book = sheet.read(cx).book();
    let hidden = book.hidden_sheets();
    if hidden.is_empty() {
        return;
    }
    let name = |i: &usize| book.sheet(*i).map(|s| s.name.clone()).unwrap_or_default();
    let mut rows: Vec<SharedString> = hidden.iter().map(|i| name(i).into()).collect();
    if hidden.len() > 1 {
        rows.push("All of them".into());
    }
    let done = sheet.clone();
    Dialog::new("Unhide Sheet")
        .width(360.)
        .rows([Row::wide(Input::list("sheet", rows, 0, 200.))])
        .on_ok(move |form, _, cx| {
            let one = form.chosen("sheet").and_then(|i| hidden.get(i));
            let chosen = one.map_or(&hidden[..], std::slice::from_ref);
            done.update(cx, |v, cx| v.show_sheets(chosen, cx));
            Ok(())
        })
        .open(window, cx);
}

pub(super) fn run(pane: &mut SheetPane, command: SheetTabCommand, cx: &mut Context<SheetPane>) {
    use SheetTabCommand as C;
    pane.sheet.update(cx, |s, cx| match command {
        C::Insert => s.insert_sheet(cx),
        C::Delete => s.delete_sheet(cx),
        C::Rename => s.rename_sheet(s.shown_sheet(), cx),
        C::Duplicate => s.duplicate_sheet(cx),
        C::Place => s.ask_to_move_sheet(cx),
        C::Hide => s.hide_sheet(cx),
        C::Unhide => s.ask_to_show_sheets(cx),
        C::Color(color) => s.set_tab_color(color, cx),
    });
}

pub(super) fn state(sheet: &SheetView) -> SheetTabState {
    let (book, here) = (sheet.book(), sheet.shown_sheet());
    SheetTabState {
        others: book.workbook().others_shown(here),
        hidden: !book.hidden_sheets().is_empty(),
        color: book.tab(here).color,
        colors: &ed_grid::TAB_COLORS,
    }
}
