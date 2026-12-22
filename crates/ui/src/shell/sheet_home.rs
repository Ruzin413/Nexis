//! The Home tab of a spreadsheet.

use super::ribbon::{Act, Button, Choices, Entry, Field, Group};
use super::sheet::{BORDERS, CELL_FILLS, NUMBER_FORMATS, entries, number_format_name};
use super::{COLORS, FONTS, SIZES, Shell, size_label};
use crate::actions::{
    AutoSum, CellVAlign, FormatCommand, MergeChoice, ParaAlign, Percent, RuleChoice, SheetCommand,
};

const MERGES: [(SheetCommand, &str); 4] = [
    (SheetCommand::Merge(MergeChoice::Center), "Merge and centre"),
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

const RULES: [(SheetCommand, &str); 15] = [
    (SheetCommand::NewRule(RuleChoice::Greater), "Greater than…"),
    (SheetCommand::NewRule(RuleChoice::Less), "Less than…"),
    (SheetCommand::NewRule(RuleChoice::Between), "Between…"),
    (SheetCommand::NewRule(RuleChoice::Equal), "Equal to…"),
    (
        SheetCommand::NewRule(RuleChoice::Text),
        "Text that contains…",
    ),
    (SheetCommand::NewRule(RuleChoice::Dates), "A date…"),
    (
        SheetCommand::NewRule(RuleChoice::Duplicates),
        "Duplicate values…",
    ),
    (SheetCommand::NewRule(RuleChoice::Top), "Top 10…"),
    (SheetCommand::NewRule(RuleChoice::Bottom), "Bottom 10…"),
    (
        SheetCommand::NewRule(RuleChoice::AboveAverage),
        "Above the average…",
    ),
    (
        SheetCommand::NewRule(RuleChoice::BelowAverage),
        "Below the average…",
    ),
    (SheetCommand::NewRule(RuleChoice::Formula), "By a formula…"),
    (SheetCommand::ManageRules, "All rules of this sheet…"),
    (
        SheetCommand::ClearRules { whole_sheet: false },
        "Clear from these cells",
    ),
    (
        SheetCommand::ClearRules { whole_sheet: true },
        "Clear from the whole sheet",
    ),
];

const RED: u32 = 0xf8696b;
const YELLOW: u32 = 0xffeb84;
const GREEN: u32 = 0x63be7b;
const SCALES: [(SheetCommand, &str); 13] = [
    (SheetCommand::DataBars(0x638ec6), "Blue data bars"),
    (SheetCommand::DataBars(0x63c384), "Green data bars"),
    (SheetCommand::DataBars(0xffb628), "Orange data bars"),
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
    (SheetCommand::IconSet("3Arrows"), "Arrows"),
    (SheetCommand::IconSet("3TrafficLights1"), "Traffic lights"),
    (SheetCommand::IconSet("3Symbols"), "Check, mark and cross"),
    (SheetCommand::IconSet("3Flags"), "Flags"),
    (SheetCommand::IconSet("5Rating"), "Ratings"),
    (SheetCommand::IconSet("5Quarters"), "Quarters"),
];

const FILLS: [(SheetCommand, &str); 2] = [
    (SheetCommand::FillDown, "Fill down (Ctrl+D)"),
    (SheetCommand::FillRight, "Fill right (Ctrl+R)"),
];

impl Shell {
    pub(super) fn sheet_home_groups(&self) -> Vec<Group> {
        vec![
            self.clipboard_group(),
            self.sheet_font_group().last_to_fold(),
            self.sheet_alignment_group(),
            self.sheet_number_group(),
            sheet_styles_group(self.format_as_table_button()),
            sheet_cells_group(),
            sheet_editing_group(),
        ]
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
                    .drop(|shell, _| {
                        let now = shell.sheet_format.text.font.clone();
                        Choices::new(FONTS.map(|name| {
                            Entry::new(name)
                                .on(now.as_deref() == Some(name))
                                .does(F::Font(name.to_owned()))
                        }))
                    })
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
                Button::new("fill", "paint-bucket", "Fill Colour")
                    .letters("H")
                    .help("The colour behind the text.")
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
                Button::new("color", "font-color", "Font Colour")
                    .letters("FC")
                    .help("The colour of the text.")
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
                ],
                vec![
                    align("left", "align-left", "Left", "AL", ParaAlign::Left),
                    align("center", "align-center", "Centre", "AC", ParaAlign::Center),
                    align("right", "align-right", "Right", "AR", ParaAlign::Right),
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
                Button::new("merge", "table-cells-merge", "Merge")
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
            vec![
                Button::new("percent", "percent", "Percent")
                    .letters("P")
                    .keys("Ctrl+Shift+%")
                    .help("Write 0.5 as 50%.")
                    .does(Act::send(Percent))
                    .into(),
            ],
        ])
    }
}

fn sheet_styles_group(table: Button) -> Group {
    Group::new("sheet-styles", "Styles", "list-checks")
        .item(
            Button::new("rules", "list-checks", "Rules")
                .letters("L")
                .help("Colour cells by what is in them: above a number, a text, a date.")
                .drop(|_, _| entries(&RULES)),
        )
        .item(
            Button::new("scales", "data-bars", "Bars and Colours")
                .letters("LS")
                .help("Bars, colours and icons that show the size of a number.")
                .drop(|_, _| entries(&SCALES)),
        )
        .item(table)
}

fn sheet_cells_group() -> Group {
    use SheetCommand as C;
    Group::new("cells", "Cells", "table")
        .item(
            Button::new("cells-insert", "rows-insert", "Insert")
                .letters("I")
                .help("New rows above the selection.")
                .does(C::InsertRows)
                .drop(|_, _| entries(&CELLS[..2])),
        )
        .item(
            Button::new("cells-delete", "rows-delete", "Delete")
                .letters("D")
                .help("Delete the selected rows.")
                .does(C::DeleteRows)
                .drop(|_, _| entries(&CELLS[2..4])),
        )
        .item(
            Button::new("cells-format", "rows-3", "Rows and Columns")
                .letters("O")
                .help("Hide, show and fit rows and columns.")
                .drop(|_, _| entries(&CELLS[4..])),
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
