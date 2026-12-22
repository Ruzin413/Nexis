//! The keyboard in the grid that inserts a table, and in the other lists that
//! are drawn by their owner. No key goes on to the document while one is open.

use super::*;
use crate::shell::slides::SlideMenu;
use crate::shell::word::WordMenu;

const MOST_ROWS: usize = 8;
const MOST_COLUMNS: usize = 10;

/// The command that inserts a table, if `menu` is the grid for one.
fn insert(menu: Menu, rows: usize, columns: usize) -> Option<Act> {
    Some(match menu {
        Menu::Word(WordMenu::NewTable) => WordCommand::InsertTable { rows, columns }.into(),
        Menu::Slides(SlideMenu::Table) => SlideCommand::InsertTable { rows, columns }.into(),
        _ => return None,
    })
}

impl Shell {
    pub(super) fn menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if key == "escape" {
            self.close_drops(window, cx);
            return;
        }
        let (rows, columns) = self.ribbon.size;
        let Some(act) = self.menu.and_then(|m| insert(m, rows, columns)) else {
            return;
        };
        if matches!(key, "enter" | "space") {
            if rows > 0 {
                self.choose(&act, window, cx);
            }
        } else if let Some(size) = next_size((rows, columns), key) {
            self.ribbon.size = size;
            cx.notify();
        }
    }

    /// The grid that inserts a table: as large as the mouse or the arrow keys
    /// say. `None` if `menu` is another list.
    pub(super) fn size_grid(&self, menu: Menu, cx: &mut Context<Self>) -> Option<Div> {
        insert(menu, 1, 1)?;
        let (rows, columns) = self.ribbon.size;
        let accent = self.accent();
        let cell = |r: usize, c: usize| {
            let on = r < rows && c < columns;
            div()
                .id(("size-cell", r * MOST_COLUMNS + c))
                .size(px(16.))
                .border_1()
                .border_color(rgb(if on { accent } else { theme::BORDER }))
                .when(on, |d| d.bg(rgb(theme::PRESSED)))
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.ribbon.size != (r + 1, c + 1) {
                        this.ribbon.size = (r + 1, c + 1);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(act) = insert(menu, r + 1, c + 1) {
                        this.choose(&act, window, cx);
                    }
                }))
        };
        let lines: Vec<Div> = (0..MOST_ROWS)
            .map(|r| {
                let cells: Vec<_> = (0..MOST_COLUMNS).map(|c| cell(r, c)).collect();
                div().flex().gap_0p5().children(cells)
            })
            .collect();
        let label = match rows {
            0 => "Insert table".to_string(),
            _ => format!("{columns} \u{d7} {rows} table"),
        };
        let grid = div().flex().flex_col().gap_0p5().p_2();
        Some(grid.child(div().pb_1().child(label)).children(lines))
    }
}

/// The size after an arrow key. The first one marks the first cell.
fn next_size((rows, columns): (usize, usize), key: &str) -> Option<(usize, usize)> {
    let (rows, columns) = match key {
        "down" | "up" | "left" | "right" | "tab" if rows == 0 => (1, 1),
        "down" => (rows + 1, columns),
        "up" => (rows - 1, columns),
        "right" | "tab" => (rows, columns + 1),
        "left" => (rows, columns - 1),
        _ => return None,
    };
    Some((rows.clamp(1, MOST_ROWS), columns.clamp(1, MOST_COLUMNS)))
}

#[test]
fn arrows_choose_the_size_of_a_table() {
    let after = |keys: &[&str]| {
        keys.iter()
            .fold((0, 0), |size, key| next_size(size, key).unwrap_or(size))
    };
    assert_eq!(after(&["down"]), (1, 1));
    assert_eq!(after(&["down", "down", "right"]), (2, 2));
    assert_eq!(after(&["right", "up", "left", "a"]), (1, 1));
    assert_eq!(after(&["down"; 20]), (8, 1));
    assert_eq!(after(&["tab"; 20]), (1, 10));
}
