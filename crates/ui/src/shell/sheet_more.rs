//! Sparklines and their tab, links, symbols and protection.

use super::Shell;
use super::pickers;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{
    ProtectCommand as P, SheetCommand, SheetMoreCommand as M, SheetReview, SheetSpark,
    SparkCommand as C, SparkLook, SparkPart,
};
use crate::color_picker::{Colors, Picked};
use crate::colors::Paint;

fn spark(command: C) -> SheetCommand {
    SheetCommand::More(M::Spark(command))
}

fn protect(command: P) -> SheetCommand {
    SheetCommand::More(M::Protect(command))
}

/// Name, icon and what it is good for.
const LOOKS: [(SparkLook, &str, &str, &str, &str); 3] = [
    (
        SparkLook::Line,
        "Line",
        "spark-line",
        "L",
        "A small line in a cell for the values beside it.",
    ),
    (
        SparkLook::Column,
        "Column",
        "spark-column",
        "O",
        "Small columns in a cell for the values beside it.",
    ),
    (
        SparkLook::WinLoss,
        "Win/Loss",
        "spark-win-loss",
        "W",
        "Shows only which values are above and which are below zero.",
    ),
];

/// The part, its name, letters and what it is.
const PARTS: [(SparkPart, &str, &str, &str); 6] = [
    (
        SparkPart::High,
        "High Point",
        "H",
        "Give the highest value a color of its own.",
    ),
    (
        SparkPart::Low,
        "Low Point",
        "W",
        "Give the lowest value a color of its own.",
    ),
    (
        SparkPart::Negative,
        "Negative Points",
        "N",
        "Give values below zero a color of their own.",
    ),
    (
        SparkPart::First,
        "First Point",
        "R",
        "Give the first value a color of its own.",
    ),
    (
        SparkPart::Last,
        "Last Point",
        "S",
        "Give the last value a color of its own.",
    ),
    (
        SparkPart::Points,
        "Markers",
        "K",
        "Mark every value of a line.",
    ),
];

const WEIGHTS: [(u16, &str); 8] = [
    (2, "¼ pt"),
    (4, "½ pt"),
    (6, "¾ pt"),
    (8, "1 pt"),
    (12, "1½ pt"),
    (18, "2¼ pt"),
    (24, "3 pt"),
    (36, "4½ pt"),
];

/// Line, Column and Win/Loss on the Insert tab.
pub(super) fn sparklines_group() -> Group {
    const LETTERS: [&str; 3] = ["SL", "SO", "SW"];
    let buttons = LOOKS.into_iter().zip(LETTERS).enumerate();
    Group::new("sparklines", "Sparklines", "spark-line").items(buttons.map(
        |(i, ((look, name, icon, _, help), letters))| {
            const IDS: [&str; 3] = ["spark-new-line", "spark-new-column", "spark-new-win-loss"];
            Button::new(IDS[i], icon, name)
                .big()
                .letters(letters)
                .help(help)
                .does(spark(C::Insert(look)))
        },
    ))
}

pub(super) fn symbols_group() -> Group {
    Group::new("sheet-symbols", "Symbols", "omega").item(
        Button::new("sheet-symbol", "omega", "Symbol")
            .big()
            .letters("U")
            .help("Put a character into the cell that is not on the keyboard.")
            .opens(pickers::symbols(|text| {
                SheetCommand::More(M::Symbol(text)).into()
            })),
    )
}

/// The color of a part, with the picker of the other ribbons.
fn part_color(id: &'static str, label: &'static str, part: SparkPart) -> Button {
    let place = SparkPart::ALL.iter().position(|p| *p == part);
    Button::new(id, "paint-bucket", label).opens(pickers::colors(
        move |shell| {
            let f = shell.sheet_format.more;
            let now = f.spark.zip(place).map_or(0, |(s, i)| s.colors[i]);
            Colors::new(f.theme, Paint::Rgb(now))
        },
        move |picked| match picked {
            Picked::Choose(paint) => Some(spark(C::Color(part, paint)).into()),
            Picked::Try(_) | Picked::Leave => None,
        },
    ))
}

fn show_group(s: SheetSpark) -> Group {
    const IDS: [&str; 6] = [
        "spark-high",
        "spark-low",
        "spark-negative",
        "spark-first",
        "spark-last",
        "spark-points",
    ];
    let line = s.look == SparkLook::Line;
    let buttons = PARTS.into_iter().enumerate();
    Group::new("spark-show", "Show", "check").items(buttons.map(
        move |(i, (part, name, letters, help))| {
            let on = s.marks[i];
            Button::new(IDS[i], if on { "checked" } else { "square" }, name)
                .letters(letters)
                .help(help)
                .on(on)
                .enabled(part != SparkPart::Points || line)
                .does(spark(C::Mark(part, !on)))
        },
    ))
}

fn style_group(s: SheetSpark) -> Group {
    let color = |id, name, part, letters, help: &'static str, on| {
        part_color(id, name, part)
            .letters(letters)
            .help(help)
            .enabled(on)
    };
    let shows = |i: usize| s.marks[i];
    Group::new("spark-style", "Colors", "paint-bucket")
        .item(
            part_color("spark-color", "Sparkline Color", SparkPart::Series)
                .big()
                .letters("C")
                .help("The color of the line or the columns."),
        )
        .items([
            color(
                "spark-color-high",
                "High Point",
                SparkPart::High,
                "MH",
                "The color of the highest value.",
                shows(0),
            ),
            color(
                "spark-color-low",
                "Low Point",
                SparkPart::Low,
                "ML",
                "The color of the lowest value.",
                shows(1),
            ),
            color(
                "spark-color-negative",
                "Negative Points",
                SparkPart::Negative,
                "MN",
                "The color of values below zero.",
                shows(2),
            ),
            color(
                "spark-color-first",
                "First Point",
                SparkPart::First,
                "MF",
                "The color of the first value.",
                shows(3),
            ),
            color(
                "spark-color-last",
                "Last Point",
                SparkPart::Last,
                "MA",
                "The color of the last value.",
                shows(4),
            ),
            color(
                "spark-color-points",
                "Markers",
                SparkPart::Points,
                "MK",
                "The color of the marks along a line.",
                shows(5) && s.look == SparkLook::Line,
            ),
        ])
        .item(
            Button::new("spark-weight", "minus", "Weight")
                .letters("T")
                .help("How thick the line is.")
                .enabled(s.look == SparkLook::Line)
                .drop(move |_, _| {
                    Choices::new(WEIGHTS.map(|(w, name)| {
                        Entry::new(name).on(w == s.weight).does(spark(C::Weight(w)))
                    }))
                }),
        )
}

impl Shell {
    pub(super) fn sheet_link_button(&self) -> Button {
        let has = self.sheet_format.more.link;
        let name = if has { "Edit Link" } else { "Link" };
        let link = || SheetCommand::More(M::Link);
        let button = Button::new("sheet-link", "link", name)
            .big()
            .letters("I2")
            .keys("Ctrl+K")
            .help("Let the cell or object open a web page, a place in this file or a mail.");
        match has {
            false => button.does(link()),
            true => button.drop(move |_, _| {
                Choices::new([
                    Entry::new("Edit Link...")
                        .icon("link")
                        .keys("Ctrl+K")
                        .does(link()),
                    Entry::new("Remove Link")
                        .icon("x")
                        .does(SheetCommand::More(M::RemoveLink)),
                ])
            }),
        }
    }

    pub(super) fn sheet_links_group(&self) -> Group {
        Group::new("sheet-links", "Links", "link").item(self.sheet_link_button())
    }

    pub(super) fn sheet_comments_group(&self) -> Group {
        let has = self.sheet_format.more.comment;
        let does = |command| SheetCommand::More(command);
        Group::new("sheet-comments", "Comments", "message-square")
            .item(
                Button::new(
                    "comment",
                    "message-square-plus",
                    if has {
                        "Reply to Comment"
                    } else {
                        "New Comment"
                    },
                )
                .big()
                .letters("C")
                .help("Write something about this cell that others can answer and settle.")
                .does(does(M::WriteComment)),
            )
            .item(
                Button::new("comment-back", "arrow-left", "Previous")
                    .letters("B")
                    .help("Go to the comment before.")
                    .does(does(M::NextComment { back: true })),
            )
            .item(
                Button::new("comment-next", "arrow-right", "Next")
                    .letters("X")
                    .help("Go to the comment after.")
                    .does(does(M::NextComment { back: false })),
            )
            .item(
                Button::new("comment-delete", "trash-2", "Delete")
                    .letters("Z")
                    .help("Delete the comments of the selected cells with their replies.")
                    .does(does(M::DeleteComments)),
            )
            .item(
                Button::new("comments-pane", "list", "Show Comments")
                    .letters("H")
                    .on(self.sheet_format.more.comments)
                    .help("List all comments of the workbook beside the sheet.")
                    .does(does(M::Review(SheetReview::Comments))),
            )
    }

    pub(super) fn sheet_protect_group(&self) -> Group {
        let f = self.sheet_format.more;
        let (sheet, book) = (f.sheet_protected, f.book_protected);
        Group::new("sheet-protect", "Protect", "lock")
            .item(
                Button::new(
                    "protect-sheet",
                    "lock",
                    if sheet {
                        "Unprotect Sheet"
                    } else {
                        "Protect Sheet"
                    },
                )
                .big()
                .letters("PS")
                .on(sheet)
                .help("Let nobody change the locked cells, with or without a password.")
                .does(protect(P::Sheet)),
            )
            .item(
                Button::new(
                    "protect-book",
                    "book-text",
                    if book {
                        "Unprotect Workbook"
                    } else {
                        "Protect Workbook"
                    },
                )
                .big()
                .letters("PW")
                .on(book)
                .help("Let nobody add, move, rename, hide or delete sheets.")
                .does(protect(P::Book)),
            )
            .item(
                Button::new("protect-ranges", "table", "Allow Edit Ranges")
                    .big()
                    .letters("U")
                    .enabled(!sheet)
                    .help("Cells that can be changed on a protected sheet, each with its own password if you like.")
                    .does(protect(P::EditRanges)),
            )
    }

    /// What the Format list of the Home tab says about protection.
    pub(super) fn protect_entries(&self) -> Vec<Entry> {
        let f = self.sheet_format.more;
        vec![
            Entry::heading("Protection"),
            Entry::new(if f.sheet_protected {
                "Unprotect Sheet..."
            } else {
                "Protect Sheet..."
            })
            .icon("lock")
            .does(protect(P::Sheet)),
            Entry::new("Lock Cells")
                .help("Locked cells cannot be changed once the sheet is protected.")
                .on(f.locked)
                .enabled(!f.sheet_protected)
                .does(protect(P::LockCells)),
            Entry::new("Hide Formulas")
                .help("Once the sheet is protected only the results show.")
                .on(f.formula_hidden)
                .enabled(!f.sheet_protected)
                .does(protect(P::HideFormulas)),
        ]
    }

    /// The Sparkline tab, while the active cell has one.
    pub(super) fn sheet_spark_groups(&self) -> Vec<Group> {
        let Some(s) = self.sheet_format.more.spark else {
            return Vec::new();
        };
        const IDS: [&str; 3] = ["spark-line", "spark-column", "spark-win-loss"];
        let kinds = LOOKS.into_iter().enumerate();
        let kinds = kinds.map(|(i, (look, name, icon, letters, help))| {
            Button::new(IDS[i], icon, name)
                .big()
                .letters(letters)
                .help(help)
                .on(s.look == look)
                .does(spark(C::Look(look)))
        });
        vec![
            Group::new("spark-data", "Sparkline", "table").item(
                Button::new("spark-edit", "table", "Edit Data")
                    .big()
                    .letters("E")
                    .help("Choose other values, or other cells for the sparklines.")
                    .does(spark(C::Data)),
            ),
            Group::new("spark-type", "Type", "spark-line").items(kinds),
            show_group(s),
            style_group(s),
            Group::new("spark-group", "Group", "group-cells")
                .item(
                    Button::new("spark-axis", "ruler", "Axis")
                        .big()
                        .letters("A")
                        .help("Where the axis begins and ends, dates, empty and hidden cells.")
                        .does(spark(C::Axis)),
                )
                .item(
                    Button::new("spark-join", "group-cells", "Group")
                        .letters("G")
                        .help("Let the selected sparklines share their looks and their axis.")
                        .does(spark(C::Group(true))),
                )
                .item(
                    Button::new("spark-part", "ungroup-cells", "Ungroup")
                        .letters("U")
                        .help("Let each selected sparkline have looks of its own.")
                        .does(spark(C::Group(false))),
                )
                .item(
                    Button::new("spark-clear", "trash-2", "Clear")
                        .letters("Q")
                        .help("Take the selected sparklines away.")
                        .does(spark(C::Clear { groups: false }))
                        .drop(|_, _| {
                            Choices::new([
                                Entry::new("Clear Selected Sparklines")
                                    .does(spark(C::Clear { groups: false })),
                                Entry::new("Clear Selected Groups")
                                    .does(spark(C::Clear { groups: true })),
                            ])
                        }),
                ),
        ]
    }
}
