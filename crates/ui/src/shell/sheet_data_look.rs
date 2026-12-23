//! Buttons of the Home tab of a spreadsheet for how cells look: decimals,
//! money, clearing, turned text and named styles.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group, Small};
use crate::actions::{ClearChoice, DataCommand, FormatPage, LookCommand, SheetCommand};

fn does(command: LookCommand) -> SheetCommand {
    SheetCommand::Data(DataCommand::Look(command))
}

/// The arrow in the corner of a group.
pub(super) fn corner(group: Group, page: FormatPage) -> Group {
    group.more(
        "Format Cells (Ctrl+1)",
        does(LookCommand::FormatCells(page)),
    )
}

/// The signs in the list Accounting: its text, the sign and an example.
const MONEY: [(&str, &str, bool, &str); 8] = [
    ("Rs. in lakhs and crores", "Rs.", true, "Rs. 12,34,567.00"),
    ("रू in lakhs and crores", "रू", true, "रू 12,34,567.00"),
    ("₹ in lakhs and crores", "₹", true, "₹ 12,34,567.00"),
    ("Rs. in thousands", "Rs.", false, "Rs. 1,234,567.00"),
    ("$ Dollar", "$", false, "$ 1,234,567.00"),
    ("€ Euro", "€", false, "€ 1,234,567.00"),
    ("£ Pound", "£", false, "£ 1,234,567.00"),
    ("¥ Yen or yuan", "¥", false, "¥ 1,234,567.00"),
];

pub(super) fn number_buttons() -> Vec<Small> {
    vec![
        Button::new("accounting", "accounting", "Accounting")
            .letters("AN")
            .help("Amounts of money, with the sign at the side of the cell and the decimals below each other.")
            .drop(|_, _| {
                let money = MONEY.map(|(name, sign, lakhs, help)| {
                    Entry::new(name)
                        .help(help)
                        .does(does(LookCommand::Accounting { sign, lakhs }))
                });
                let more = Entry::new("More currencies…")
                    .does(does(LookCommand::FormatCells(FormatPage::Number)));
                Choices::new(money.into_iter().chain([Entry::line(), more]))
            })
            .into(),
    ]
}

pub(super) fn decimal_buttons() -> Vec<Small> {
    vec![
        Button::new("comma-style", "comma-style", "Comma Style")
            .letters("K")
            .help("Write 1234567 as 1,234,567.00.")
            .does(does(LookCommand::Comma))
            .into(),
        Button::new("decimals-more", "decimals-more", "Increase Decimal")
            .letters("0")
            .help("Show one more digit after the point.")
            .does(does(LookCommand::Decimals(true)))
            .into(),
        Button::new("decimals-less", "decimals-less", "Decrease Decimal")
            .letters("9")
            .help("Show one digit less after the point. The number itself stays as exact as it is.")
            .does(does(LookCommand::Decimals(false)))
            .into(),
    ]
}

pub(super) fn clear_button() -> Button {
    Button::new("clear", "eraser", "Clear")
        .letters("E")
        .help("Take away everything in the selected cells, or only the formats, contents, notes or links.")
        .drop(|_, _| {
            let entry = |name: &'static str, what| {
                Entry::new(name).does(does(LookCommand::Clear(what)))
            };
            Choices::new([
                entry("Clear All", ClearChoice::All),
                entry("Clear Formats", ClearChoice::Formats),
                entry("Clear Contents", ClearChoice::Contents).keys("Delete"),
                entry("Clear Notes and Comments", ClearChoice::Notes),
                entry("Remove Links", ClearChoice::Links),
            ])
        })
}

const TURNS: [(&str, Option<i8>); 5] = [
    ("Turned up (45°)", Some(45)),
    ("Turned down (45°)", Some(-45)),
    ("Letters below each other", None),
    ("Straight up", Some(90)),
    ("Straight down", Some(-90)),
];

/// Headings of [`Shell::cell_style_button`] and the styles below them.
const STYLES: [(&str, &[&str]); 5] = [
    (
        "Good, Bad and Neutral",
        &["Normal", "Good", "Bad", "Neutral"],
    ),
    (
        "Data and Model",
        &[
            "Calculation",
            "Check Cell",
            "Explanatory Text",
            "Input",
            "Linked Cell",
            "Note",
            "Output",
            "Warning Text",
        ],
    ),
    (
        "Titles and Headings",
        &[
            "Title",
            "Heading 1",
            "Heading 2",
            "Heading 3",
            "Heading 4",
            "Total",
        ],
    ),
    (
        "Colors of the Theme",
        &[
            "Accent1",
            "Accent2",
            "Accent3",
            "Accent4",
            "Accent5",
            "Accent6",
            "60% - Accent1",
            "60% - Accent2",
            "60% - Accent3",
            "60% - Accent4",
            "60% - Accent5",
            "60% - Accent6",
            "40% - Accent1",
            "40% - Accent2",
            "40% - Accent3",
            "40% - Accent4",
            "40% - Accent5",
            "40% - Accent6",
            "20% - Accent1",
            "20% - Accent2",
            "20% - Accent3",
            "20% - Accent4",
            "20% - Accent5",
            "20% - Accent6",
        ],
    ),
    (
        "Numbers",
        &["Comma", "Comma [0]", "Currency", "Currency [0]", "Percent"],
    ),
];

impl Shell {
    pub(super) fn orientation_button(&self) -> Button {
        let on = self.sheet_format.look.turned;
        Button::new("orientation", "turn-text", "Orientation")
            .letters("FQ")
            .on(on)
            .help("Turn the text, so that long headings fit above narrow columns.")
            .drop(|shell, _| {
                let look = &shell.sheet_format.look;
                let turns = TURNS.map(|(name, to)| {
                    Entry::new(name)
                        .on(look.turned && look.turn == to)
                        .does(does(LookCommand::Turn(to)))
                });
                let own = Entry::new("Own degrees…")
                    .does(does(LookCommand::FormatCells(FormatPage::Alignment)));
                Choices::new(turns.into_iter().chain([Entry::line(), own]))
            })
    }

    pub(super) fn cell_style_button(&self) -> Button {
        Button::new("cell-styles", "cell-styles", "Cell Styles")
            .letters("J")
            .help("Ready looks with a name, such as Good, Bad, Input, Total and headings.")
            .drop(|shell, _| {
                let look = &shell.sheet_format.look;
                let entry = |name: &str| {
                    let style = look.styles.iter().find(|s| s.name == name)?;
                    let act = does(LookCommand::CellStyle(name.to_owned()));
                    let entry = Entry::new(name.to_owned()).on(look.style == name).does(act);
                    Some(match style.fill.or(style.color) {
                        Some(color) => entry.swatch(Some(color)),
                        None => entry,
                    })
                };
                let known = |name: &str| STYLES.iter().any(|(_, list)| list.contains(&name));
                let own = look.styles.iter().filter(|s| s.own && !known(&s.name));
                let own: Vec<_> = own.filter_map(|s| entry(&s.name)).collect();
                let head = (!own.is_empty()).then(|| Entry::heading("Of This Workbook"));
                let rest = STYLES.iter().flat_map(|(name, list)| {
                    std::iter::once(Entry::heading(*name))
                        .chain(list.iter().filter_map(|name| entry(name)))
                });
                Choices::new(head.into_iter().chain(own).chain(rest))
            })
    }
}
