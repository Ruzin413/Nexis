//! The Home tab of a spreadsheet.

use super::ribbon::{Act, Button, Choices, Entry, Field, Group};
use super::sheet::{BORDERS, CELL_FILLS, NUMBER_FORMATS, entries, number_format_name};
use super::sheet_data_look::{clear_button, corner, decimal_buttons, number_buttons};
use super::{COLORS, SIZES, Shell, pickers, size_label};
use crate::actions::{
    AutoSum, CellVAlign, Copy, Cut, FormatCommand, FormatPage, MergeChoice, ParaAlign, Paste,
    Percent, RuleChoice, SheetCommand, SheetPasteCommand, SheetTabCommand, SheetTabState,
};
use crate::fonts;

const MERGES: [(SheetCommand, &str); 4] = [
    (SheetCommand::Merge(MergeChoice::Center), "Merge & Center"),
    (SheetCommand::Merge(MergeChoice::Across), "Merge across"),
    (SheetCommand::Merge(MergeChoice::One), "Merge cells"),
    (SheetCommand::Merge(MergeChoice::Unmerge), "Unmerge cells"),
];

const CELLS: [(SheetCommand, &str); 9] = [
    (SheetCommand::InsertRows, "Insert rows above"),
    (SheetCommand::InsertColumns, "Insert columns to the left"),
    (SheetCommand::DeleteRows, "Delete rows"),
    (SheetCommand::DeleteColumns, "Delete columns"),
    (SheetCommand::HideRows, "Hide rows"),
    (SheetCommand::UnhideRows, "Unhide rows"),
    (SheetCommand::HideColumns, "Hide columns"),
    (SheetCommand::UnhideColumns, "Unhide columns"),
    (SheetCommand::FitRows, "Fit row height"),
];

const SORTS: [(SheetCommand, &str); 7] = [
    (
        SheetCommand::Sort { descending: false },
        "Sort A to Z, smallest first",
    ),
    (
        SheetCommand::Sort { descending: true },
        "Sort Z to A, largest first",
    ),
    (SheetCommand::OpenSort, "Sort by several columns…"),
    (SheetCommand::ToggleFilter, "Filter buttons (Ctrl+Shift+L)"),
    (SheetCommand::FilterByCell, "Show only rows with this value"),
    (SheetCommand::ReapplyFilter, "Filter again"),
    (SheetCommand::ClearFilter, "Take the filter away"),
];

/// The entries of Conditional Formatting, by heading.
type Rules = (&'static str, &'static [(SheetCommand, &'static str)]);

const RED: u32 = 0xf8696b;
const YELLOW: u32 = 0xffeb84;
const GREEN: u32 = 0x63be7b;
const BLUE_BAR: u32 = 0x638ec6;
const GREEN_BAR: u32 = 0x63c384;
const ORANGE_BAR: u32 = 0xffb628;

const RULES: [Rules; 6] = [
    (
        "Highlight Cells Rules",
        &[
            (SheetCommand::NewRule(RuleChoice::Greater), "Greater than…"),
            (SheetCommand::NewRule(RuleChoice::Less), "Less than…"),
            (SheetCommand::NewRule(RuleChoice::Between), "Between…"),
            (SheetCommand::NewRule(RuleChoice::Equal), "Equal to…"),
            (
                SheetCommand::NewRule(RuleChoice::Text),
                "Text that contains…",
            ),
            (
                SheetCommand::NewRule(RuleChoice::Dates),
                "A date occurring…",
            ),
            (
                SheetCommand::NewRule(RuleChoice::Duplicates),
                "Duplicate values…",
            ),
        ],
    ),
    (
        "Top/Bottom Rules",
        &[
            (SheetCommand::NewRule(RuleChoice::Top), "Top 10…"),
            (SheetCommand::NewRule(RuleChoice::Bottom), "Bottom 10…"),
            (
                SheetCommand::NewRule(RuleChoice::AboveAverage),
                "Above average…",
            ),
            (
                SheetCommand::NewRule(RuleChoice::BelowAverage),
                "Below average…",
            ),
        ],
    ),
    (
        "Data Bars",
        &[
            (SheetCommand::DataBars(BLUE_BAR), "Blue"),
            (SheetCommand::DataBars(GREEN_BAR), "Green"),
            (SheetCommand::DataBars(ORANGE_BAR), "Orange"),
        ],
    ),
    (
        "Color Scales",
        &[
            (
                SheetCommand::ColorScale(&[RED, YELLOW, GREEN]),
                "Red to yellow to green",
            ),
            (
                SheetCommand::ColorScale(&[GREEN, YELLOW, RED]),
                "Green to yellow to red",
            ),
            (SheetCommand::ColorScale(&[0xffffff, RED]), "White to red"),
            (
                SheetCommand::ColorScale(&[0xffffff, GREEN]),
                "White to green",
            ),
        ],
    ),
    (
        "Icon Sets",
        &[
            (SheetCommand::IconSet("3Arrows"), "Arrows"),
            (SheetCommand::IconSet("3TrafficLights1"), "Traffic lights"),
            (SheetCommand::IconSet("3Symbols"), "Check, mark and cross"),
            (SheetCommand::IconSet("3Flags"), "Flags"),
            (SheetCommand::IconSet("5Rating"), "Ratings"),
            (SheetCommand::IconSet("5Quarters"), "Quarters"),
        ],
    ),
    (
        "Rules",
        &[
            (
                SheetCommand::NewRule(RuleChoice::Formula),
                "New rule with a formula…",
            ),
            (SheetCommand::ManageRules, "Manage rules…"),
            (
                SheetCommand::ClearRules { whole_sheet: false },
                "Clear rules from these cells",
            ),
            (
                SheetCommand::ClearRules { whole_sheet: true },
                "Clear rules from the whole sheet",
            ),
        ],
    ),
];

fn rule_choices() -> Choices {
    Choices::new(RULES.iter().flat_map(|(name, list)| {
        let entries = list.iter().map(|(command, label)| {
            let entry = Entry::new(*label).does(command.clone());
            match command {
                SheetCommand::DataBars(color) => entry.swatch(Some(*color)),
                _ => entry,
            }
        });
        std::iter::once(Entry::heading(*name)).chain(entries)
    }))
}

const FILLS: [(SheetCommand, &str); 2] = [
    (SheetCommand::FillDown, "Fill down (Ctrl+D)"),
    (SheetCommand::FillRight, "Fill right (Ctrl+R)"),
];

impl Shell {
    pub(super) fn sheet_home_groups(&self) -> Vec<Group> {
        vec![
            self.sheet_clipboard_group(),
            corner(self.sheet_font_group(), FormatPage::Font).last_to_fold(),
            corner(self.sheet_alignment_group(), FormatPage::Alignment),
            corner(self.sheet_number_group(), FormatPage::Number),
            sheet_styles_group(self.format_as_table_button()).item(self.cell_style_button()),
            sheet_cells_group(),
            sheet_editing_group(),
        ]
    }

    fn sheet_clipboard_group(&self) -> Group {
        use SheetPasteCommand as P;
        let painting = self.sheet_format.painting;
        Group::new("clipboard", "Clipboard", "clipboard-paste")
            .item(
                Button::new("paste", "clipboard-paste", "Paste")
                    .big()
                    .letters("V")
                    .keys("Ctrl+V")
                    .help("Put in what you copied or cut last.")
                    .does(Act::send(Paste))
                    .drop(|shell, _| {
                        let copied = shell.sheet_format.copied;
                        let entry = |name: &'static str, p| {
                            Entry::new(name)
                                .enabled(copied)
                                .does(SheetCommand::Paste(p))
                        };
                        Choices::new([
                            Entry::new("Paste").keys("Ctrl+V").does(Act::send(Paste)),
                            Entry::new("Values")
                                .keys("Ctrl+Shift+V")
                                .help("Also of other programs: what is in the cells, in the look of this place.")
                                .does(SheetCommand::Paste(P::Values)),
                            entry("Formulas", P::Formulas),
                            entry("Formats", P::Formats),
                            entry("Transpose", P::Transposed),
                            entry("Link", P::Link),
                            Entry::line(),
                            entry("Paste Special…", P::Ask).keys("Ctrl+Alt+V"),
                        ])
                    }),
            )
            .item(
                Button::new("cut", "scissors", "Cut")
                    .letters("X")
                    .keys("Ctrl+X")
                    .help("Take the selection out, to paste it somewhere else.")
                    .does(Act::send(Cut)),
            )
            .item(
                Button::new("copy", "copy", "Copy")
                    .letters("C")
                    .keys("Ctrl+C")
                    .help("Copy the selection, to paste it somewhere else.")
                    .does(Act::send(Copy)),
            )
            .item(
                Button::new("painter", "paintbrush", "Format Painter")
                    .letters("FP")
                    .on(painting)
                    .help("Give the cells you select next the look of these.")
                    .does(SheetCommand::Paste(P::Painter)),
            )
    }

    fn sheet_font_group(&self) -> Group {
        use FormatCommand as F;
        let f = &self.sheet_format.text;
        let font = f.font.clone().unwrap_or_default();
        let size = f.size.map(size_label).unwrap_or_default();
        let toggle = |id, label, keys: &'static str, letters, on, command: F| {
            Button::new(id, id, label)
                .keys(keys)
                .letters(letters)
                .on(on)
                .does(command)
        };
        Group::new("font-group", "Font", "type").rows([
            vec![
                Field::new("font", "Font", font, 130.)
                    .letters("FF")
                    .help("The font of the selected cells.")
                    .opens(pickers::fonts(
                        |shell| {
                            let now = shell.sheet_format.text.font.clone();
                            (now.unwrap_or_default().into(), None)
                        },
                        |picked| match picked {
                            fonts::Picked::Choose(name) => Some(F::Font(name.to_string()).into()),
                            other => Some(pickers::try_font(&other)),
                        },
                    ))
                    .into(),
                Field::new("size", "Font Size", size, 52.)
                    .letters("FS")
                    .help("How large the text is, in points.")
                    .drop(|shell, _| {
                        let now = shell.sheet_format.text.size;
                        Choices::new(SIZES.map(|size| {
                            Entry::new(size_label(size))
                                .on(now == Some(size))
                                .does(F::Size(size))
                        }))
                    })
                    .into(),
                Button::new("grow", "font-grow", "Larger")
                    .letters("FG")
                    .help("One size larger.")
                    .does(F::Grow(true))
                    .into(),
                Button::new("shrink", "font-shrink", "Smaller")
                    .letters("FK")
                    .help("One size smaller.")
                    .does(F::Grow(false))
                    .into(),
            ],
            vec![
                toggle("bold", "Bold", "Ctrl+B", "1", f.bold, F::Bold).into(),
                toggle("italic", "Italic", "Ctrl+I", "2", f.italic, F::Italic).into(),
                toggle(
                    "underline",
                    "Underline",
                    "Ctrl+U",
                    "3",
                    f.underline,
                    F::Underline,
                )
                .into(),
                toggle(
                    "strikethrough",
                    "Strikethrough",
                    "Ctrl+5",
                    "4",
                    f.strike,
                    F::Strike,
                )
                .into(),
                Button::new("borders", "borders", "Borders")
                    .letters("B")
                    .help("Lines around the selected cells.")
                    .drop(|_, _| {
                        Choices::new(
                            BORDERS
                                .map(|(b, name)| Entry::new(name).does(SheetCommand::Borders(b))),
                        )
                    })
                    .into(),
                Button::new("fill", "paint-bucket", "Fill Color")
                    .letters("H")
                    .help("The color behind the text.")
                    .color(self.sheet_format.fill)
                    .drop(|shell, _| {
                        let now = shell.sheet_format.fill;
                        Choices::new(CELL_FILLS.map(|(color, name)| {
                            Entry::new(name)
                                .swatch(color)
                                .on(now == color)
                                .does(SheetCommand::Fill(color))
                        }))
                    })
                    .into(),
                Button::new("color", "font-color", "Font Color")
                    .letters("FC")
                    .help("The color of the text.")
                    .color(f.color)
                    .drop(|shell, _| {
                        let now = shell.sheet_format.text.color;
                        Choices::new(COLORS.map(|(color, name)| {
                            Entry::new(name)
                                .swatch(color)
                                .on(now == color)
                                .does(F::Color(color))
                        }))
                    })
                    .into(),
            ],
        ])
    }

    fn sheet_alignment_group(&self) -> Group {
        let f = &self.sheet_format;
        let vertical = |id, icon, label, letters, v: CellVAlign| {
            Button::new(id, icon, label)
                .letters(letters)
                .on(f.v_align == v)
                .does(SheetCommand::VAlign(v))
                .into()
        };
        let align = |id, icon, label, letters, a: ParaAlign| {
            Button::new(id, icon, label)
                .letters(letters)
                .on(f.align == Some(a))
                .does(FormatCommand::Align(a))
                .into()
        };
        Group::new("alignment", "Alignment", "align-left")
            .rows([
                vec![
                    vertical("top", "align-top", "Top", "AT", CellVAlign::Top),
                    vertical("middle", "align-middle", "Middle", "AM", CellVAlign::Middle),
                    vertical("bottom", "align-bottom", "Bottom", "AB", CellVAlign::Bottom),
                    self.orientation_button().into(),
                ],
                vec![
                    align("left", "align-left", "Left", "AL", ParaAlign::Left),
                    align("center", "align-center", "Center", "AC", ParaAlign::Center),
                    align("right", "align-right", "Right", "AR", ParaAlign::Right),
                    Button::new("indent-less", "indent-less", "Decrease Indent")
                        .letters("5")
                        .help("Move the text back toward the edge of the cell.")
                        .does(FormatCommand::Indent(false))
                        .into(),
                    Button::new("indent-more", "indent-more", "Increase Indent")
                        .letters("6")
                        .help("Move the text away from the edge of the cell.")
                        .does(FormatCommand::Indent(true))
                        .into(),
                ],
            ])
            .item(
                Button::new("wrap", "wrap-text", "Wrap Text")
                    .letters("W")
                    .on(f.wrap)
                    .help("Long text goes on in a new line of the same cell.")
                    .does(SheetCommand::Wrap),
            )
            .item(
                Button::new("merge", "table-cells-merge", "Merge & Center")
                    .letters("M")
                    .help("Make one cell of several.")
                    .does(SheetCommand::Merge(MergeChoice::Center))
                    .drop(|_, _| entries(&MERGES)),
            )
    }

    fn sheet_number_group(&self) -> Group {
        let now = number_format_name(&self.sheet_format.number_format);
        Group::new("number", "Number", "hash").rows([
            vec![
                Field::new("number-format", "Number Format", now, 130.)
                    .letters("N")
                    .help("How the numbers in these cells are written.")
                    .drop(|shell, _| {
                        let now = number_format_name(&shell.sheet_format.number_format);
                        Choices::new(NUMBER_FORMATS.map(|(code, name)| {
                            Entry::new(name)
                                .on(now == name)
                                .does(SheetCommand::NumberFormat(code))
                        }))
                    })
                    .into(),
            ],
            number_buttons()
                .into_iter()
                .chain([Button::new("percent", "percent", "Percent")
                    .letters("P")
                    .keys("Ctrl+Shift+%")
                    .help("Write 0.5 as 50%.")
                    .does(Act::send(Percent))
                    .into()])
                .chain(decimal_buttons())
                .collect(),
        ])
    }
}

fn sheet_styles_group(table: Button) -> Group {
    Group::new("sheet-styles", "Styles", "list-checks")
        .item(
            Button::new("rules", "data-bars", "Conditional Formatting")
                .letters("L")
                .help("Colors, bars and icons that depend on what is in the cells.")
                .drop(|_, _| rule_choices()),
        )
        .item(table)
}

fn tab_entry(command: SheetTabCommand, name: &'static str) -> Entry {
    Entry::new(name).does(SheetCommand::Tabs(command))
}

/// Entries for cells, then those for the whole sheet.
fn cell_choices(cells: &'static [(SheetCommand, &'static str)], sheet: Vec<Entry>) -> Choices {
    let cells = cells.iter();
    let cells = cells.map(|(command, name)| Entry::new(*name).does(command.clone()));
    Choices::new(cells.chain([Entry::line()]).chain(sheet))
}

fn sheet_entries(now: &SheetTabState, protection: Vec<Entry>) -> Vec<Entry> {
    use SheetTabCommand as T;
    let mut out = vec![
        tab_entry(T::Rename, "Rename sheet"),
        tab_entry(T::Duplicate, "Duplicate sheet"),
        tab_entry(T::Place, "Move or copy sheet…"),
        tab_entry(T::Hide, "Hide sheet").enabled(now.others),
        tab_entry(T::Unhide, "Unhide sheet…").enabled(now.hidden),
    ];
    out.extend(protection);
    // The longest part comes last: the list scrolls in a low window.
    out.push(Entry::heading("Tab Color"));
    let none = std::iter::once((None, "No Color"));
    let colors = none.chain(now.colors.iter().map(|(c, name)| (Some(*c), *name)));
    out.extend(colors.map(|(color, name)| {
        tab_entry(T::Color(color), name)
            .swatch(color)
            .on(now.color == color)
    }));
    out
}

fn sheet_cells_group() -> Group {
    use SheetCommand as C;
    use SheetTabCommand as T;
    Group::new("cells", "Cells", "table")
        .item(
            Button::new("cells-insert", "rows-insert", "Insert")
                .letters("I")
                .help("New rows above the selection.")
                .does(C::InsertRows)
                .drop(|_, _| {
                    let sheet = tab_entry(T::Insert, "Insert sheet").keys("Shift+F11");
                    cell_choices(&CELLS[..2], vec![sheet])
                }),
        )
        .item(
            Button::new("cells-delete", "rows-delete", "Delete")
                .letters("D")
                .help("Delete the selected rows.")
                .does(C::DeleteRows)
                .drop(|shell, _| {
                    let others = shell.sheet_format.tabs.others;
                    let sheet = tab_entry(T::Delete, "Delete sheet").enabled(others);
                    cell_choices(&CELLS[2..4], vec![sheet])
                }),
        )
        .item(
            Button::new("cells-format", "rows-3", "Format")
                .letters("O")
                .help("Hide, show and fit rows and columns; name, move and color the sheet.")
                .drop(|shell, _| {
                    let entries = sheet_entries(&shell.sheet_format.tabs, shell.protect_entries());
                    cell_choices(&CELLS[4..], entries)
                }),
        )
}

fn sheet_editing_group() -> Group {
    use SheetCommand as C;
    Group::new("editing", "Editing", "sigma")
        .item(
            Button::new("sum", "sigma", "AutoSum")
                .letters("U")
                .keys("Alt+=")
                .help("Add up the numbers above or beside this cell.")
                .does(Act::send(AutoSum)),
        )
        .item(
            Button::new("fill-cells", "copy-plus", "Fill")
                .letters("FI")
                .help("Copy the first cell of the selection into the others.")
                .drop(|_, _| entries(&FILLS)),
        )
        .item(clear_button())
        .split()
        .item(
            Button::new("sort", "funnel", "Sort and Filter")
                .letters("S")
                .help("Put rows in order, or show only some of them.")
                .drop(|_, _| entries(&SORTS)),
        )
        .item(
            Button::new("replace", "search", "Find and Replace")
                .letters("FD")
                .keys("Ctrl+F")
                .help("Find text or numbers, and put others in their place.")
                .does(C::Replace),
        )
}
