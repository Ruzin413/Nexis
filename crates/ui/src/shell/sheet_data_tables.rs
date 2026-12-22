//! The Table tab of a spreadsheet, while the active cell is in a table, and
//! the button that makes one.

use std::rc::Rc;

use gpui::{
    Bounds, Context, Div, IntoElement, MouseButton, Pixels, SharedString, Window, canvas, div,
    fill, point, prelude::*, px, size,
};

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group, tip};
use crate::actions::SheetCommand;
use crate::theme::{self, rgb};

/// The table of the active cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetTable {
    pub name: String,
    pub style: Option<String>,
    pub header: bool,
    pub totals: bool,
    pub first_column: bool,
    pub last_column: bool,
    pub banded_rows: bool,
    pub banded_columns: bool,
    pub filter: bool,
}

/// What a table shows or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TablePart {
    Header,
    Totals,
    BandedRows,
    FirstColumn,
    LastColumn,
    BandedColumns,
    Filter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableCommand {
    /// Opens the dialog for a new table.
    New,
    /// Gives the table a style, or makes one of the cells. An empty name
    /// takes the style away.
    Style(SharedString),
    /// Shows a style without changing the file, until `EndTry`.
    Try(SharedString),
    EndTry,
    Toggle(TablePart),
    Rename,
    Resize,
    ToCells,
    Select,
}

impl From<TableCommand> for super::ribbon::Act {
    fn from(command: TableCommand) -> Self {
        SheetCommand::Table(command).into()
    }
}

/// One cell of the small picture of a style, colours as 0xRRGGBB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileCell {
    pub fill: Option<u32>,
    pub ink: Option<u32>,
    pub top: Option<u32>,
    pub bottom: Option<u32>,
    pub left: Option<u32>,
    pub right: Option<u32>,
}

pub const TILE_ROWS: usize = 5;
pub const TILE_COLS: usize = 5;

/// The picture of a style in the gallery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleTile {
    /// As in files, such as `TableStyleMedium2`.
    pub name: SharedString,
    pub cells: [[TileCell; TILE_COLS]; TILE_ROWS],
}

/// All styles. Compared by address: whoever makes them keeps them.
#[derive(Clone, Debug, Default)]
pub struct StyleTiles(pub Option<Rc<[StyleTile]>>);

impl PartialEq for StyleTiles {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

impl StyleTiles {
    pub(super) fn list(&self) -> &[StyleTile] {
        self.0.as_deref().unwrap_or_default()
    }
}

/// `TableStyleMedium2` as "Medium 2", and its section.
fn plain_name(style: &str) -> (&'static str, String) {
    let rest = style
        .strip_prefix("TableStyle")
        .or_else(|| style.strip_prefix("PivotStyle"))
        .unwrap_or(style);
    for section in ["Light", "Medium", "Dark"] {
        if let Some(number) = rest.strip_prefix(section) {
            return (section, format!("{section} {number}"));
        }
    }
    ("Custom", rest.to_owned())
}

const TILE_W: f32 = 58.;
const TILE_H: f32 = 40.;

/// Draws a style as a small table.
fn picture(cells: [[TileCell; TILE_COLS]; TILE_ROWS]) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let (w, h) = (
                bounds.size.width / TILE_COLS as f32,
                bounds.size.height / TILE_ROWS as f32,
            );
            let line = |window: &mut Window, x, y, w, h, color: u32| {
                window.paint_quad(fill(Bounds::new(point(x, y), size(w, h)), rgb(color)));
            };
            for (r, row) in cells.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    let (x, y) = (
                        bounds.origin.x + w * c as f32,
                        bounds.origin.y + h * r as f32,
                    );
                    let paper = cell.fill.unwrap_or(0xffffff);
                    line(window, x, y, w, h, paper);
                    let (dash, thin) = (w * 0.5, px(1.));
                    let ink = cell.ink.unwrap_or(0x000000);
                    line(window, x + w * 0.25, y + h * 0.5, dash, thin, ink);
                    for (color, at, wide) in [
                        (cell.top, (x, y), true),
                        (cell.bottom, (x, y + h - thin), true),
                        (cell.left, (x, y), false),
                        (cell.right, (x + w - thin, y), false),
                    ] {
                        if let Some(color) = color {
                            let (w, h) = if wide { (w, thin) } else { (thin, h) };
                            line(window, at.0, at.1, w, h, color);
                        }
                    }
                }
            }
        },
    )
    .w(px(TILE_W))
    .h(px(TILE_H))
}

/// The gallery: every style as a picture. The sheet shows the one the mouse
/// is on.
pub(super) fn style_choices(
    tiles: &StyleTiles,
    now: Option<&str>,
    act: fn(SharedString) -> SheetCommand,
    tries: fn(SharedString) -> SheetCommand,
    leave: SheetCommand,
) -> Choices {
    let mut entries = Vec::new();
    let mut last = "";
    for tile in tiles.list() {
        let (section, name) = plain_name(&tile.name);
        if section != last {
            entries.push(Entry::heading(section));
            last = section;
        }
        let cells = tile.cells;
        entries.push(
            Entry::new(name)
                .draw(move || picture(cells).into_any_element())
                .on(now == Some(&*tile.name))
                .does(act(tile.name.clone()))
                .tries(tries(tile.name.clone())),
        );
    }
    entries.push(Entry::heading("Without a style"));
    entries.push(
        Entry::new("No style")
            .help("Leaves only the formatting of the cells themselves.")
            .draw(|| picture(Default::default()).into_any_element())
            .on(now == Some(""))
            .does(act("".into()))
            .tries(tries("".into())),
    );
    Choices::new(entries).tiles(7).leave(leave)
}

impl Shell {
    fn table_style_choices(&self) -> Choices {
        let table = self.sheet_format.table.as_ref();
        style_choices(
            &self.sheet_format.table_styles,
            table.map(|t| t.style.as_deref().unwrap_or_default()),
            |s| SheetCommand::Table(TableCommand::Style(s)),
            |s| SheetCommand::Table(TableCommand::Try(s)),
            SheetCommand::Table(TableCommand::EndTry),
        )
    }

    /// For the Home tab.
    pub(super) fn format_as_table_button(&self) -> Button {
        Button::new("format-as-table", "table-style", "Format as Table")
            .help("Turns the cells around the selection into a table with this look, which grows, sorts and filters by itself.")
            .letters("T")
            .drop(|shell, _| shell.table_style_choices())
    }

    /// For the Insert tab.
    pub(super) fn new_table_button(&self) -> Button {
        Button::new("new-table", "table", "Table")
            .big()
            .keys("Ctrl+T")
            .letters("T")
            .help("Turns cells into a table: new rows join it by themselves, formulas fill down, and every column can be sorted and filtered.")
            .enabled(self.sheet_format.table.is_none())
            .does(TableCommand::New)
    }

    /// The Table tab.
    pub(super) fn sheet_table_groups(&self) -> Vec<Group> {
        let table = self.sheet_format.table.clone().unwrap_or_default();
        let part = |id, icon: &'static str, label, on, part, help: &'static str| {
            Button::new(id, icon, label)
                .on(on)
                .help(help)
                .does(TableCommand::Toggle(part))
        };
        let name = Group::new("table-name", "Name and Size", "tag")
            .item(
                Button::new("table-rename", "tag", table.name.clone())
                    .help("The name formulas use for the table, as in =SUM(Sales[Amount]). Click to change it.")
                    .letters("A")
                    .does(TableCommand::Rename),
            )
            .item(
                Button::new("table-resize", "table-resize", "Resize Table")
                    .help("Lets the table cover more or fewer cells. Pulling its lower right corner does the same.")
                    .letters("R")
                    .does(TableCommand::Resize),
            )
            .item(
                Button::new("table-select", "square", "Select Table")
                    .help("Selects the data of the table; once more, the header and total row too.")
                    .letters("S")
                    .does(TableCommand::Select),
            );
        let tools = Group::new("table-tools", "Tools", "table").item(
            Button::new("table-to-cells", "table-plain", "To Plain Cells")
                .help("Ends the table and keeps its content and look.")
                .letters("G")
                .does(TableCommand::ToCells),
        );
        let parts = Group::new("table-parts", "Show", "list-checks")
            .item(
                part(
                    "table-header",
                    "panel-top",
                    "Header Row",
                    table.header,
                    TablePart::Header,
                    "Shows the names of the columns above the data.",
                )
                .letters("O"),
            )
            .item(
                part(
                    "table-totals",
                    "table-total",
                    "Total Row",
                    table.totals,
                    TablePart::Totals,
                    "Adds a row below the data with the sum, average or count of every column you choose.",
                )
                .keys("Ctrl+Shift+T")
                .letters("T"),
            )
            .item(
                part(
                    "table-filter",
                    "funnel",
                    "Filter Buttons",
                    table.filter,
                    TablePart::Filter,
                    "Shows the arrows in the header that sort and filter.",
                )
                .enabled(table.header),
            )
            .item(part(
                "table-banded-rows",
                "rows-3",
                "Banded Rows",
                table.banded_rows,
                TablePart::BandedRows,
                "Shades every other row.",
            ))
            .item(part(
                "table-banded-columns",
                "columns-3",
                "Banded Columns",
                table.banded_columns,
                TablePart::BandedColumns,
                "Shades every other column.",
            ))
            .split()
            .item(part(
                "table-first-column",
                "panel-left",
                "First Column",
                table.first_column,
                TablePart::FirstColumn,
                "Makes the first column stand out.",
            ))
            .item(part(
                "table-last-column",
                "panel-right",
                "Last Column",
                table.last_column,
                TablePart::LastColumn,
                "Makes the last column stand out.",
            ));
        let styles = Group::new("table-styles", "Styles", "table-style")
            .own(&[462., 330., 198.], |shell, width, _, cx| {
                shell.style_strip(width, cx)
            })
            .item(
                Button::new("table-all-styles", "table-style", "All Styles")
                    .big()
                    .letters("Q")
                    .help("Every look for a table. The sheet shows the one the mouse is on.")
                    .drop(|shell, _| shell.table_style_choices()),
            );
        vec![name, tools, parts, styles]
    }

    /// The styles next to that of the table, as many as fit.
    fn style_strip(&self, width: f32, cx: &mut Context<Self>) -> Div {
        const SPACE: f32 = 66.;
        let now = self
            .sheet_format
            .table
            .as_ref()
            .and_then(|t| t.style.as_deref());
        let tiles = self.sheet_format.table_styles.list();
        let fit = (width / SPACE) as usize;
        // Begins with the first of the seven that share a line of the gallery.
        let at = tiles.iter().position(|t| now == Some(&*t.name));
        let at = at.or_else(|| tiles.iter().position(|t| t.name.ends_with("Medium1")));
        let section = |i: usize| plain_name(&tiles[i].name).0;
        let first = at.map_or(0, |at| {
            let start = (0..=at)
                .rev()
                .take_while(|i| section(*i) == section(at))
                .last();
            let start = start.unwrap_or(at);
            start + (at - start) / fit.max(1) * fit
        });
        div().flex().items_center().h_full().children(
            tiles
                .iter()
                .skip(first)
                .take(fit)
                .enumerate()
                .map(|(i, tile)| {
                    let (name, on) = (tile.name.clone(), now == Some(&*tile.name));
                    let shown = name.clone();
                    div()
                        .id(("table-style", i))
                        .p_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(rgb(theme::PRESSED)))
                        .hover(|s| s.bg(rgb(theme::HOVER)))
                        .child(picture(tile.cells))
                        .tooltip(tip(plain_name(&name).1, "", ""))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_hover(cx.listener(move |_, inside: &bool, _, cx| {
                            cx.emit(SheetCommand::Table(match inside {
                                true => TableCommand::Try(shown.clone()),
                                false => TableCommand::EndTry,
                            }));
                        }))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SheetCommand::Table(TableCommand::Style(name.clone())));
                        }))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_have_plain_names() {
        assert_eq!(
            plain_name("TableStyleMedium2"),
            ("Medium", "Medium 2".into())
        );
        assert_eq!(
            plain_name("PivotStyleLight16"),
            ("Light", "Light 16".into())
        );
        assert_eq!(plain_name("My look"), ("Custom", "My look".into()));
    }
}
