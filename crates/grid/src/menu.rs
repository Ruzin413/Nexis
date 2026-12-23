//! The right-click menu.

use ed_model::sheet_ops::Axis;
use gpui::{Context, IntoElement, Pixels, Point, anchored, deferred, div, prelude::*, px, rgb};

use crate::filter::FilterOf;
use crate::names::Named;
use crate::nav::{Dir, Rect};
use crate::shape::Merge;
use crate::sort::SortKey;
use crate::view::{Hit, SheetView, theme};

/// What the menu was opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContextMenu {
    Cells,
    Rows,
    Cols,
    Drawing,
    Tab,
}

pub(crate) type Command = fn(&mut SheetView, &mut Context<SheetView>);

/// `None` is a line between groups.
pub(crate) type Item = Option<(&'static str, Command)>;

const EDIT: [Item; 4] = [
    Some(("Cut", |v, cx| v.cut(cx))),
    Some(("Copy", |v, cx| v.copy(cx))),
    Some(("Paste", |v, cx| v.paste(cx))),
    None,
];

#[derive(Clone, Copy)]
struct On {
    merged: bool,
    note: bool,
    talk: bool,
    filter: bool,
    link: bool,
}

fn items(menu: ContextMenu, on: On, more: Vec<Item>) -> Vec<Item> {
    let mut out = EDIT.to_vec();
    let rest: &[Item] = match menu {
        ContextMenu::Tab | ContextMenu::Drawing => return more,
        ContextMenu::Rows => &[
            Some(("Insert rows above", |v, cx| v.insert_rows(cx))),
            Some(("Delete rows", |v, cx| v.delete_rows(cx))),
            Some(("Clear contents", |v, cx| v.clear_selection(cx))),
            None,
            Some(("Fit row height", |v, cx| v.fit_rows(cx))),
            Some(("Hide rows", |v, cx| v.set_hidden(Axis::Rows, true, cx))),
            Some(("Unhide rows", |v, cx| v.set_hidden(Axis::Rows, false, cx))),
            Some(("Format cells… (Ctrl+1)", |v, cx| {
                v.open_format_cells(0, cx)
            })),
        ],
        ContextMenu::Cols => &[
            Some(("Insert columns to the left", |v, cx| v.insert_cols(cx))),
            Some(("Delete columns", |v, cx| v.delete_cols(cx))),
            Some(("Clear contents", |v, cx| v.clear_selection(cx))),
            None,
            Some(("Hide columns", |v, cx| v.set_hidden(Axis::Cols, true, cx))),
            Some(("Unhide columns", |v, cx| {
                v.set_hidden(Axis::Cols, false, cx)
            })),
            Some(("Format cells… (Ctrl+1)", |v, cx| {
                v.open_format_cells(0, cx)
            })),
        ],
        ContextMenu::Cells => &[
            Some(("Insert rows above", |v, cx| v.insert_rows(cx))),
            Some(("Insert columns to the left", |v, cx| v.insert_cols(cx))),
            Some(("Delete rows", |v, cx| v.delete_rows(cx))),
            Some(("Delete columns", |v, cx| v.delete_cols(cx))),
            Some(("Clear contents", |v, cx| v.clear_selection(cx))),
            None,
            Some(("Sort A to Z, smallest first", |v, cx| {
                v.sort_by_active(false, cx)
            })),
            Some(("Sort Z to A, largest first", |v, cx| {
                v.sort_by_active(true, cx)
            })),
            Some(("Show only rows with this value", |v, cx| {
                v.filter_by_active(cx)
            })),
        ],
    };
    out.extend(rest);
    if menu == ContextMenu::Cells {
        if on.filter {
            out.push(Some(("Take the filter away", |v, cx| v.remove_filter(cx))));
        }
        out.extend(more);
        out.push(None);
        match on.link {
            false => out.push(Some(("Link…", |v, cx| v.ask_link(cx)))),
            true => {
                out.push(Some(("Open the link", |v, cx| v.open_link(cx))));
                out.push(Some(("Edit the link…", |v, cx| v.ask_link(cx))));
                out.push(Some(("Remove the link", |v, cx| v.remove_link(cx))));
            }
        }
        match on.talk {
            false => out.push(Some(("New comment…", |v, cx| v.write_comment(cx)))),
            true => {
                out.push(Some(("Reply to the comment…", |v, cx| {
                    v.write_comment(cx)
                })));
                out.push(Some(("Delete the comment", |v, cx| v.delete_comments(cx))));
            }
        }
        match on.note {
            false if on.talk => {}
            false => out.push(Some(("New note…", |v, cx| v.edit_note(cx)))),
            true => {
                out.push(Some(("Edit the note…", |v, cx| v.edit_note(cx))));
                out.push(Some(("Delete the note", |v, cx| v.delete_notes(cx))));
            }
        }
        out.push(Some(("Format cells… (Ctrl+1)", |v, cx| {
            v.open_format_cells(0, cx)
        })));
        out.push(Some(match on.merged {
            true => (
                "Unmerge cells",
                |v: &mut SheetView, cx: &mut Context<SheetView>| v.unmerge(cx),
            ),
            false => ("Merge and center", |v, cx| v.merge(Merge::Center, cx)),
        }));
    }
    out
}

impl SheetView {
    pub(crate) fn open_menu(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let hit = self.hit(pos);
        self.press_part(pos);
        if matches!(hit, Hit::Outside) || !self.finish_edit(cx) {
            return;
        }
        let all = self.rects();
        // Outside the selection, the click selects first.
        let menu = match hit {
            Hit::Row(row) | Hit::RowBorder(row) => {
                let on = |r: &Rect| r.full_rows() && (r.top..=r.bottom).contains(&row);
                if !all.iter().any(on) {
                    self.select_rows(row, row);
                }
                ContextMenu::Rows
            }
            Hit::Col(col) | Hit::ColBorder(col) => {
                let on = |r: &Rect| r.full_cols() && (r.left..=r.right).contains(&col);
                if !all.iter().any(on) {
                    self.select_cols(col, col);
                }
                ContextMenu::Cols
            }
            Hit::Cell(at) => {
                if !all.iter().any(|r| r.contains(at)) {
                    self.go(at, false);
                }
                match self.rect() {
                    r if r == Rect::whole_sheet() => ContextMenu::Cells,
                    r if r.full_rows() => ContextMenu::Rows,
                    r if r.full_cols() => ContextMenu::Cols,
                    _ => ContextMenu::Cells,
                }
            }
            Hit::Corner => {
                self.sel.select_rect(Rect::whole_sheet());
                ContextMenu::Cells
            }
            Hit::Drawing(index, _) => {
                if !self.is_chosen(index) {
                    self.choose(vec![index]);
                }
                ContextMenu::Drawing
            }
            Hit::Outside | Hit::Button(_) | Hit::Bar(..) => return,
        };
        self.close_panels();
        self.menu = Some((menu, pos));
        self.done(cx);
    }

    pub(crate) fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (menu, pos) = self.menu?;
        let merged = self
            .book
            .merges_in(self.sheet, self.rect())
            .next()
            .is_some();
        let of = self.book.filter_for(self.sheet, self.sel.active);
        let filter = self.book.filter_of(self.sheet, of).is_some();
        let more = match menu {
            ContextMenu::Tab => {
                let others = self.book.workbook().others_shown(self.sheet);
                crate::tabs::menu_items(others, !self.book.hidden_sheets().is_empty())
            }
            ContextMenu::Drawing => self.object_items(),
            _ => {
                let mut more = self.table_items();
                more.extend(self.pivot_items());
                more
            }
        };
        let colors = (menu == ContextMenu::Tab).then(|| self.render_tab_colors(cx));
        let on = On {
            merged,
            note: self.has_note(),
            talk: self.has_talk(),
            filter,
            link: self.link().is_some(),
        };
        // The sheets of a protected workbook stay as they are.
        let fixed = menu == ContextMenu::Tab && self.book.workbook().protection.structure;
        let rows = items(menu, on, more)
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let Some((label, command)) = item else {
                    return div()
                        .my_1()
                        .h(px(1.))
                        .bg(rgb(theme::BORDER))
                        .into_any_element();
                };
                let row = div().id(("sheet-menu", i)).px_3().py_1().rounded_sm();
                let row = row.named_as(gpui::Role::MenuItem, label);
                if fixed {
                    return row
                        .text_color(rgb(theme::MUTED))
                        .opacity(0.6)
                        .child(label)
                        .into_any_element();
                }
                row.hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.menu = None;
                        window.focus(&v.focus, cx);
                        command(v, cx);
                    }))
                    .into_any_element()
            });
        let list = popup()
            .min_w(px(200.))
            .children(rows)
            .children(colors)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.menu = None;
                cx.notify();
            }));
        Some(deferred(anchored().position(pos).snap_to_window().child(list)).with_priority(1))
    }

    /// Deletes what the selected cells hold, as the Delete key does.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| book.clear_all(sheet, &ranges));
    }

    /// Selects `at` and brings it into view.
    pub(crate) fn show_cell(&mut self, at: ed_model::sheet::CellRef, cx: &mut Context<Self>) {
        self.go(at, false);
        self.scroll_to(at);
        self.done(cx);
    }

    /// Sorts the table around the selection by the active cell's column.
    pub fn sort_by_active(&mut self, descending: bool, cx: &mut Context<Self>) {
        if self.active_pivot().is_some() {
            return self.sort_pivot(descending, cx);
        }
        let col = self.sel.active.col;
        self.formatting(cx, |book, sheet, r| {
            let (table, header) = book.table_at(sheet, r);
            book.sort(sheet, table, &[SortKey { col, descending }], header)
        });
    }

    /// Shows only the rows of the table with the active cell's value in its
    /// column, on top of what is filtered already.
    pub fn filter_by_active(&mut self, cx: &mut Context<Self>) {
        if self.active_pivot().is_some() {
            return self.keep_pivot_item(cx);
        }
        let at = self.sel.active;
        self.formatting(cx, |book, sheet, _| book.filter_by_cell(sheet, at));
    }

    /// Filters again after cells changed.
    pub fn reapply_filter(&mut self, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, _| book.reapply_filter(sheet));
    }

    /// Shows every row again and takes the filter away.
    pub fn remove_filter(&mut self, cx: &mut Context<Self>) {
        let at = self.sel.active;
        self.formatting(cx, |book, sheet, _| match book.filter_for(sheet, at) {
            FilterOf::Table(id) => book.set_table_filter(sheet, id, false),
            FilterOf::Sheet if book.filter(sheet).is_some() || book.advanced(sheet).is_some() => {
                book.set_filter(sheet, None)
            }
            FilterOf::Sheet => Ok(()),
        });
    }

    /// Copies the first row of the selection down, or its first column right;
    /// from a single row or column, what is before it.
    pub fn fill_into_selection(&mut self, dir: Dir, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, r| {
            let (mut from, mut to) = (r, r);
            if dir == Dir::Down {
                to.top -= u32::from(r.top == r.bottom && r.top > 0);
                from.top = to.top;
                from.bottom = to.top;
            } else {
                to.left -= u32::from(r.left == r.right && r.left > 0);
                from.left = to.left;
                from.right = to.left;
            }
            book.copy_into(sheet, from, to)
        });
    }
}

/// A floating box for menus and small dialogs.
pub(crate) fn popup() -> gpui::Stateful<gpui::Div> {
    div()
        .id("sheet-popup")
        .occlude()
        .flex()
        .flex_col()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .text_color(rgb(theme::TEXT))
        .shadow_md()
}
