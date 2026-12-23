//! The tabs of a selected table: its design and its layout.

use gpui::{AnyElement, div, prelude::*, px};

use super::Shell;
use super::number::Number;
use super::ribbon::{Button, Choices, Entry, Group};
use super::slides_gallery::{PICTURE, Tile, gallery};
use crate::actions::{
    FormatCommand as F, ParaAlign, SLIDE_TABLE_PARTS, SlideAnchor, SlideCellLines as L,
    SlideCommand as C, SlideHomeCommand as H, SlideTableCommand as T, SlideTableLook,
    SlideTablePick, SlideTextTurn, TableCommand,
};
use crate::color_picker::{Colors, Picked};
use crate::colors::Paint;
use crate::theme::rgb;

const BORDERS: [(L, &str); 10] = [
    (L::None, "No Border"),
    (L::All, "All Borders"),
    (L::Outside, "Outside Borders"),
    (L::Inside, "Inside Borders"),
    (L::Top, "Top Border"),
    (L::Bottom, "Bottom Border"),
    (L::Left, "Left Border"),
    (L::Right, "Right Border"),
    (L::InsideAcross, "Inside Horizontal Border"),
    (L::InsideDown, "Inside Vertical Border"),
];
const PENS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];
const DASHES: [(&str, &str); 7] = [
    ("solid", "Solid"),
    ("sysDot", "Dots"),
    ("sysDash", "Short dashes"),
    ("dash", "Dashes"),
    ("lgDash", "Long dashes"),
    ("dashDot", "Dash and dot"),
    ("lgDashDotDot", "Long dash and two dots"),
];
/// Points: left and right, above and below.
const MARGINS: [(&str, f64, f64); 4] = [
    ("Normal", 7.2, 3.6),
    ("None", 0.0, 0.0),
    ("Narrow", 3.6, 3.6),
    ("Wide", 10.8, 10.8),
];

fn act(t: T) -> C {
    C::Cells(t)
}

/// A small table in a style.
fn sample(look: &SlideTableLook) -> AnyElement {
    let (w, h) = (PICTURE.0 - 6., PICTURE.1 - 4.);
    let (cw, ch) = (w / 4., h / 5.);
    let part = |x: f32, y: f32, w: f32, h: f32, color: u32| {
        let d = div().absolute().left(px(x)).top(px(y));
        d.w(px(w)).h(px(h)).bg(rgb(color))
    };
    let mut all = Vec::new();
    if let Some(back) = look.back {
        all.push(part(0., 0., w, h, back));
    }
    for (r, (fills, words)) in look.fills.iter().zip(&look.words).enumerate() {
        let y = r as f32 * ch;
        for (c, (fill, word)) in fills.iter().zip(words).enumerate() {
            let x = c as f32 * cw;
            if let Some(fill) = fill {
                all.push(part(x, y, cw, ch, *fill));
            }
            all.push(part(x + 3., y + ch / 2., cw - 6., 1., *word));
        }
    }
    for (r, lines) in look.across.iter().enumerate() {
        for (c, color) in lines.iter().enumerate() {
            let y = (r as f32 * ch).min(h - 1.);
            all.extend(color.map(|k| part(c as f32 * cw, y, cw, 1., k)));
        }
    }
    for (r, lines) in look.down.iter().enumerate() {
        for (c, color) in lines.iter().enumerate() {
            let x = (c as f32 * cw).min(w - 1.);
            all.extend(color.map(|k| part(x, r as f32 * ch, 1., ch, k)));
        }
    }
    div()
        .w(px(PICTURE.0))
        .h(px(PICTURE.1))
        .p(px(2.))
        .bg(gpui::white())
        .child(div().relative().w(px(w)).h(px(h)).children(all))
        .into_any_element()
}

fn tiles(shell: &Shell) -> Vec<Tile> {
    let state = &shell.slide_ribbon.state.table;
    let looks = (0..state.looks.len()).map(|i| {
        let look = &state.looks[i];
        let all = state.looks.clone();
        Tile {
            on: state.style.as_deref() == Some(look.id),
            ..Tile::new(
                look.name.clone(),
                move || sample(&all[i]),
                act(T::Style(Some(look.id))),
            )
        }
    });
    looks.collect()
}

impl Shell {
    pub(super) fn slide_table_design_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state.table;
        let parts = SLIDE_TABLE_PARTS.iter().enumerate().map(|(i, (_, name))| {
            let ids = ["part-0", "part-1", "part-2", "part-3", "part-4", "part-5"];
            let letters = ["O", "T", "R", "M", "N", "U"];
            Button::new(ids[i], if s.parts[i] { "check" } else { "square" }, *name)
                .letters(letters[i])
                .on(s.parts[i])
                .help("Whether this part of the table looks different in its style.")
                .does(act(T::Part(i)))
        });
        let options = Group::new("table-options", "Table Style Options", "list-checks");
        let styles = gallery(
            Group::new("table-styles", "Table Styles", "table-style"),
            "table-style-strip",
            tiles,
            Button::new("table-style-list", "table-style", "All Styles")
                .letters("A")
                .help("Colors and lines for the whole table, in the colors of the theme."),
        )
        .item(
            Button::new("cell-fill", "paint-bucket", "Shading")
                .letters("H")
                .help("The color behind the selected cells.")
                .color(s.fill)
                .opens(super::pickers::colors(
                    |shell| {
                        let now = shell.slide_ribbon.state.table.fill;
                        let now = now.map_or(Paint::Clear, Paint::Rgb);
                        Colors::new(shell.slide_colors(), now).clear("No fill")
                    },
                    |picked| match picked {
                        Picked::Choose(paint) => Some(act(T::Fill(paint)).into()),
                        _ => None,
                    },
                )),
        )
        .item(
            Button::new("cell-borders", "borders", "Borders")
                .letters("B")
                .help("Lines around the selected cells, drawn with the pen beside.")
                .drop(|_, _| {
                    Choices::new(
                        BORDERS.map(|(side, name)| Entry::new(name).does(act(T::Borders(side)))),
                    )
                }),
        )
        .item(
            Button::new("clear-cells", "remove-formatting", "Clear Cells")
                .letters("C")
                .help("Fill and lines of the selected cells as the style has them.")
                .does(act(T::ClearCells)),
        );
        let weight = format!("{} pt", s.pen_width);
        let dash = DASHES.iter().find(|d| d.0 == s.pen_dash);
        let pen = Group::new("table-pen", "Border Pen", "pen-line")
            .item(
                Button::new("pen-dash", "minus", dash.map_or("Solid", |d| d.1))
                    .letters("L")
                    .help("Pen Style: the dashes of the next border.")
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.table.pen_dash;
                        Choices::new(DASHES.map(|(dash, name)| {
                            Entry::new(name).on(now == dash).does(act(T::PenDash(dash)))
                        }))
                    }),
            )
            .item(
                Button::new("pen-width", "line-spacing", weight)
                    .letters("W")
                    .help("Pen Weight: how thick the next border is.")
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.table.pen_width;
                        Choices::new(PENS.map(|w| {
                            Entry::new(format!("{w} pt"))
                                .on(now == w)
                                .does(act(T::PenWidth(w)))
                        }))
                    }),
            )
            .item(
                Button::new("pen-color", "pen-line", "Pen Color")
                    .letters("P")
                    .help("The color of the next border.")
                    .color(Some(s.pen_color))
                    .opens(super::pickers::colors(
                        |shell| {
                            let now = shell.slide_ribbon.state.table.pen_color;
                            Colors::new(shell.slide_colors(), Paint::Rgb(now))
                        },
                        |picked| match picked {
                            Picked::Choose(paint) => Some(act(T::PenColor(paint)).into()),
                            _ => None,
                        },
                    )),
            );
        vec![options.items(parts), styles, pen]
    }

    pub(super) fn slide_table_layout_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state.table;
        let home = self.slide_ribbon.state.home;
        let format = self.text_format();
        let edit = |id, icon, name, letters, help, c| {
            Button::new(id, icon, name)
                .letters(letters)
                .help(help)
                .does(C::Table(c))
        };
        let table = Group::new("table-select", "Table", "table").item(
            Button::new("table-pick", "mouse-pointer", "Select")
                .big()
                .letters("K")
                .help("All cells of the table, of this row or of this column.")
                .drop(|_, _| {
                    let one = |name, what| Entry::new(name).does(act(T::Select(what)));
                    Choices::new([
                        one("Select Table", SlideTablePick::Table),
                        one("Select Column", SlideTablePick::Columns),
                        one("Select Row", SlideTablePick::Rows),
                    ])
                }),
        );
        let rows = Group::new("table-rows", "Rows & Columns", "rows-3")
            .item(
                Button::new("table-delete", "trash-2", "Delete")
                    .big()
                    .letters("D")
                    .help("Takes away the selected rows or columns, or the whole table.")
                    .drop(|_, _| {
                        let one = |name, c| Entry::new(name).does(C::Table(c));
                        Choices::new([
                            one("Delete Columns", TableCommand::DeleteColumn),
                            one("Delete Rows", TableCommand::DeleteRow),
                            one("Delete Table", TableCommand::DeleteTable),
                        ])
                    }),
            )
            .item(edit(
                "row-above",
                "arrow-up",
                "Insert Above",
                "V",
                "A new row above; with several rows selected, as many.",
                TableCommand::RowAbove,
            ))
            .item(edit(
                "row-below",
                "arrow-down",
                "Insert Below",
                "E",
                "A new row below; with several rows selected, as many.",
                TableCommand::RowBelow,
            ))
            .item(edit(
                "column-left",
                "arrow-left",
                "Insert Left",
                "L",
                "A new column to the left; with several selected, as many.",
                TableCommand::ColumnLeft,
            ))
            .item(edit(
                "column-right",
                "arrow-right",
                "Insert Right",
                "R",
                "A new column to the right; with several selected, as many.",
                TableCommand::ColumnRight,
            ));
        let merge = Group::new("table-merge", "Merge", "table-cells-merge")
            .item(
                Button::new("merge-cells", "table-cells-merge", "Merge Cells")
                    .letters("M")
                    .help("Makes one cell of the selected ones. Drag over cells to select them.")
                    .enabled(s.can_merge)
                    .does(act(T::Merge)),
            )
            .item(
                Button::new("split-cell", "table-cells-split", "Split Cells")
                    .letters("P")
                    .help("Makes several cells of this one.")
                    .enabled(s.can_split)
                    .does(act(T::AskSplit)),
            );
        let size = Group::new("cell-size", "Cell Size", "table-resize").rows([
            vec![
                Number::length("row-height", "Height", s.row_height)
                    .range(0.0, 4032.0)
                    .letters("H")
                    .help("The height of the selected rows. Text makes them higher.")
                    .does(|v| act(T::RowHeight(v)).into())
                    .into(),
                Button::new("even-rows", "distribute-down", "Distribute Rows")
                    .letters("N")
                    .help("Makes the rows as high as each other.")
                    .does(act(T::EvenRows))
                    .into(),
            ],
            vec![
                Number::length("column-width", "Width", s.column_width)
                    .range(7.2, 4032.0)
                    .letters("W")
                    .help("The width of the selected columns.")
                    .does(|v| act(T::ColumnWidth(v)).into())
                    .into(),
                Button::new("even-columns", "distribute-across", "Distribute Columns")
                    .letters("Y")
                    .help("Makes the columns as wide as each other.")
                    .does(act(T::EvenColumns))
                    .into(),
            ],
        ]);
        let across = |id, icon, name, keys: &'static str, letters, a| {
            Button::new(id, icon, name)
                .keys(keys)
                .letters(letters)
                .on(format.align == a)
                .does(F::Align(a))
        };
        let down = |id, icon, name, letters, a| {
            Button::new(id, icon, name)
                .letters(letters)
                .on(home.anchor == Some(a))
                .does(C::Home(H::Anchor(a)))
        };
        let align = Group::new("cell-align", "Alignment", "align-middle").rows([
            vec![
                across(
                    "cell-left",
                    "align-left",
                    "Align Left",
                    "Ctrl+L",
                    "TL",
                    ParaAlign::Left,
                )
                .into(),
                across(
                    "cell-center",
                    "align-center",
                    "Center",
                    "Ctrl+E",
                    "TC",
                    ParaAlign::Center,
                )
                .into(),
                across(
                    "cell-right",
                    "align-right",
                    "Align Right",
                    "Ctrl+R",
                    "TR",
                    ParaAlign::Right,
                )
                .into(),
                Button::new("cell-direction", "turn-text", "Text Direction")
                    .letters("G")
                    .help("Turns the text in the selected cells.")
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.home.direction;
                        let one = |name, to| {
                            Entry::new(name)
                                .on(now == Some(to))
                                .does(C::Home(H::Direction(to)))
                        };
                        Choices::new([
                            one("Horizontal", SlideTextTurn::Across),
                            one("Rotate all text 90°", SlideTextTurn::Down),
                            one("Rotate all text 270°", SlideTextTurn::Up),
                        ])
                    })
                    .into(),
            ],
            vec![
                down("cell-top", "align-top", "Align Top", "AT", SlideAnchor::Top).into(),
                down(
                    "cell-middle",
                    "align-middle",
                    "Center Vertically",
                    "AC",
                    SlideAnchor::Middle,
                )
                .into(),
                down(
                    "cell-bottom",
                    "align-bottom",
                    "Align Bottom",
                    "AB",
                    SlideAnchor::Bottom,
                )
                .into(),
                Button::new("cell-margins", "page-margins", "Cell Margins")
                    .letters("I")
                    .help("The room between the text and the lines of the cell.")
                    .drop(|_, _| {
                        Choices::new(MARGINS.map(|(name, across, down)| {
                            Entry::new(name).does(act(T::Margins(across, down)))
                        }))
                    })
                    .into(),
            ],
        ]);
        vec![
            table,
            rows,
            merge,
            size,
            align,
            self.slide_size_group("table-size", "Table Size"),
            self.slide_arrange_group(),
        ]
    }
}
