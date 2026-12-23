//! The View tab of a spreadsheet.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{SheetCommand, SheetViewCommand as V};

/// Percent.
const ZOOMS: [u16; 7] = [200, 150, 125, 100, 75, 50, 25];

impl Shell {
    pub(super) fn sheet_view_groups(&self) -> Vec<Group> {
        use SheetCommand as C;
        let now = self.sheet_format.view;
        vec![
            self.sheet_page_views(),
            Group::new("sheet-show", "Show", "eye").items([
                Button::new("gridlines", "gridlines", "Gridlines")
                    .letters("VG")
                    .help("The thin lines between the cells.")
                    .on(now.gridlines)
                    .does(C::View(V::Gridlines)),
                Button::new("headings", "table", "Headings")
                    .letters("VH")
                    .help("The letters above the columns and the numbers beside the rows.")
                    .on(now.headings)
                    .does(C::View(V::Headings)),
                Button::new("formula-bar", "formula-bar", "Formula Bar")
                    .letters("VF")
                    .help("The line above the sheet with the whole content of a cell.")
                    .on(now.formula_bar)
                    .does(C::View(V::FormulaBar)),
            ]),
            Group::new("zoom", "Zoom", "search")
                .item(
                    Button::new("zoom-choice", "search", "Zoom")
                        .big()
                        .letters("Q")
                        .help("How large the sheet is shown. Ctrl and the mouse wheel do it too.")
                        .drop(|shell, _| {
                            let now = shell.sheet_format.view.zoom;
                            Choices::new(ZOOMS.map(|z| {
                                Entry::new(format!("{z}%"))
                                    .on(now == z)
                                    .does(C::View(V::Zoom(z)))
                            }))
                        }),
                )
                .item(
                    Button::new("zoom-100", "zoom-100", "100%")
                        .big()
                        .letters("J")
                        .help("The size it has on paper.")
                        .does(C::View(V::Zoom(100))),
                )
                .item(
                    Button::new("zoom-selection", "zoom-selection", "Zoom to Selection")
                        .big()
                        .letters("G")
                        .help("Let the selected cells fill the window.")
                        .does(C::View(V::ZoomToSelection)),
                ),
            Group::new("window", "Window", "snowflake")
                .item(
                Button::new("freeze", "snowflake", "Freeze")
                    .big()
                    .letters("F")
                    .help("Keep the first rows and columns in sight while you scroll.")
                    .drop(|_, _| {
                        Choices::new([
                            Entry::new("Above and left of this cell")
                                .help("The rows above and the columns left of it stay.")
                                .does(C::FreezeHere),
                            Entry::new("Top row").does(C::FreezeTopRow),
                            Entry::new("First column").does(C::FreezeFirstColumn),
                            Entry::line(),
                            Entry::new("Unfreeze").does(C::Unfreeze),
                        ])
                    }),
                )
                .item(
                    Button::new("split", "split-window", "Split")
                        .big()
                        .letters("S")
                        .help("Divide the window above and left of this cell. Each part scrolls on its own; pull the bars to move them, double click one to remove it.")
                        .on(now.split)
                        .does(C::View(V::Split)),
                ),
        ]
    }
}
