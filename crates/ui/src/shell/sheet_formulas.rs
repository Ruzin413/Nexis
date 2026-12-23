//! The Formulas tab of a spreadsheet. New buttons send
//! `SheetCommand::Formula`.

use super::Shell;
use super::ribbon::{Act, Button, Choices, Entry, Group};
use crate::actions::{AutoSum, FormulaCommand, SheetCommand};

fn does(command: FormulaCommand) -> SheetCommand {
    SheetCommand::Formula(command)
}

/// The totals below AutoSum.
fn totals() -> Choices {
    let total = |name: &'static str, function, help: &'static str| {
        let act = does(FormulaCommand::Total(function));
        Entry::new(name).help(help).does(act)
    };
    Choices::new([
        Entry::new("Sum").keys("Alt+=").does(Act::send(AutoSum)),
        total("Average", "AVERAGE", "The sum divided by the count."),
        total(
            "Count Numbers",
            "COUNT",
            "How many of the cells have a number.",
        ),
        total("Max", "MAX", "The largest number."),
        total("Min", "MIN", "The smallest number."),
    ])
}

impl Shell {
    pub(super) fn sheet_formulas_groups(&self) -> Vec<Group> {
        vec![
            self.function_group(),
            self.names_group(),
            self.trace_group(),
            self.calculation_group(),
        ]
    }

    fn function_group(&self) -> Group {
        /// Id, icon, name, letters, and the kinds in the list.
        type Book = (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static [&'static str],
        );
        const BOOKS: [Book; 7] = [
            ("fx-money", "book-money", "Financial", "I", &["Financial"]),
            ("fx-logic", "book-logic", "Logical", "L", &["Logical"]),
            ("fx-text", "book-text", "Text", "T", &["Text"]),
            ("fx-date", "book-date", "Date & Time", "E", &["Date & Time"]),
            (
                "fx-lookup",
                "book-lookup",
                "Lookup & Reference",
                "O",
                &["Lookup & Reference"],
            ),
            ("fx-math", "book-math", "Math & Trig", "G", &["Math & Trig"]),
            (
                "fx-more",
                "book-more",
                "More Functions",
                "Q",
                &["Statistical", "Engineering", "Information", "Database"],
            ),
        ];
        let group = Group::new("functions", "Function Library", "sigma")
            .item(
                Button::new("insert-function", "function", "Insert Function")
                    .big()
                    .letters("F")
                    .keys("Shift+F3")
                    .help("Find a function by what it does, in English or Nepali, and fill it in step by step.")
                    .does(does(FormulaCommand::Function(None))),
            )
            .item(
                Button::new("sum-big", "sigma", "AutoSum")
                    .big()
                    .letters("U")
                    .keys("Alt+=")
                    .help("Add up the numbers above or beside this cell. The arrow has average, count, largest and smallest.")
                    .does(Act::send(AutoSum))
                    .drop(|_, _| totals()),
            )
            .item(
                Button::new("fx-recent", "clock", "Recently Used")
                    .letters("R")
                    .help("The functions you used last.")
                    .drop(|shell, _| {
                        let recent = shell.sheet_format.formulas.recent.iter();
                        Choices::new(recent.map(|&(name, help)| {
                            Entry::new(name)
                                .help(help)
                                .does(does(FormulaCommand::Function(Some(name))))
                        }))
                    }),
            );
        BOOKS.into_iter().fold(group, |group, book| {
            let (id, icon, name, letters, kinds) = book;
            group.item(
                Button::new(id, icon, name)
                    .letters(letters)
                    .help("Choose a function of this kind. Point at one to read what it does.")
                    .drop(move |shell, _| {
                        let library = shell.sheet_format.formulas.library.0;
                        let shelves = library.iter().filter(|s| kinds.contains(&s.name));
                        let entries = shelves.flat_map(|s| {
                            let head = (kinds.len() > 1).then(|| Entry::heading(s.name));
                            head.into_iter()
                                .chain(s.functions.iter().map(|&(name, help)| {
                                    Entry::new(name)
                                        .help(help)
                                        .does(does(FormulaCommand::Function(Some(name))))
                                }))
                        });
                        Choices::new(entries)
                    }),
            )
        })
    }

    fn names_group(&self) -> Group {
        let any = !self.sheet_format.formulas.names.is_empty();
        Group::new("names-group", "Defined Names", "tag")
            .item(
                Button::new("names", "tag", "Name Manager")
                    .big()
                    .letters("N")
                    .keys("Ctrl+F3")
                    .help("See, change and remove the names of this workbook.")
                    .does(SheetCommand::Names),
            )
            .item(
                Button::new("define-name", "tag-plus", "Define Name")
                    .letters("MD")
                    .help("Give the selected cells a name, to use in formulas in place of their address.")
                    .does(does(FormulaCommand::DefineName)),
            )
            .item(
                Button::new("use-name", "show-formulas", "Use in Formula")
                    .letters("S")
                    .help(match any {
                        true => "Put a name into the formula you are typing, or begin one with it.",
                        false => "This workbook has no names yet. Define one first.",
                    })
                    .enabled(any)
                    .drop(|shell, _| {
                        let names = shell.sheet_format.formulas.names.iter();
                        Choices::new(names.map(|n| {
                            Entry::new(n.clone()).does(does(FormulaCommand::Insert(n.clone())))
                        }))
                    }),
            )
            .item(
                Button::new("names-from-labels", "names-from-labels", "Create from Selection")
                    .letters("C")
                    .keys("Ctrl+Shift+F3")
                    .help("Name the selected rows or columns after the labels at their edge.")
                    .does(does(FormulaCommand::NamesFromSelection)),
            )
    }

    fn trace_group(&self) -> Group {
        let now = &self.sheet_format.formulas;
        Group::new("auditing", "Formula Auditing", "trace-back")
            .item(
                Button::new("trace-precedents", "trace-back", "Trace Precedents")
                    .letters("P")
                    .help("Draw arrows from the cells this formula reads. Press again for one step further back; double-click an arrow to go along it.")
                    .does(does(FormulaCommand::TracePrecedents)),
            )
            .item(
                Button::new("trace-dependents", "trace-on", "Trace Dependents")
                    .letters("D")
                    .help("Draw arrows to the formulas that read this cell. Press again for one step further.")
                    .does(does(FormulaCommand::TraceDependents)),
            )
            .item(
                Button::new("remove-arrows", "trace-off", "Remove Arrows")
                    .letters("AA")
                    .help("Take all arrows away.")
                    .enabled(now.arrows)
                    .does(does(FormulaCommand::RemoveArrows)),
            )
            .item(
                Button::new("show-formulas", "show-formulas", "Show Formulas")
                    .letters("H")
                    .keys("Ctrl+`")
                    .help("Show the formulas in the cells in place of their results.")
                    .on(now.shows_formulas)
                    .does(does(FormulaCommand::ShowFormulas)),
            )
            .item(
                Button::new("check-errors", "check-errors", "Error Checking")
                    .letters("K")
                    .help("Say in plain words what is wrong in this cell or the next one with an error, and offer to repair it.")
                    .does(does(FormulaCommand::CheckErrors)),
            )
            .item(
                Button::new("evaluate-formula", "steps", "Evaluate Formula")
                    .letters("V")
                    .help("Show step by step how this cell comes to its result.")
                    .does(does(FormulaCommand::Evaluate)),
            )
            .item(
                Button::new("watch-window", "watch-cells", "Watch Window")
                    .big()
                    .letters("W")
                    .help("Keep the selected cells and their values in sight wherever you work.")
                    .on(now.watches)
                    .does(does(FormulaCommand::Watch)),
            )
    }

    fn calculation_group(&self) -> Group {
        let now = &self.sheet_format.formulas;
        let by_hand = now.by_hand;
        Group::new("calculation", "Calculation", "calculator")
            .item(
                Button::new("calculation-options", "calculator", "Calculation Options")
                    .big()
                    .letters("X")
                    .help("Choose whether formulas follow every change, or wait until you ask.")
                    .drop(move |_, _| {
                        Choices::new([
                            Entry::new("Automatic")
                                .help("Results follow every change.")
                                .on(!by_hand)
                                .does(does(FormulaCommand::CalculateByHand(false))),
                            Entry::new("Manual")
                                .help("Results wait for F9: for workbooks that take long.")
                                .on(by_hand)
                                .does(does(FormulaCommand::CalculateByHand(true))),
                            Entry::line(),
                            Entry::new("Calculate Everything")
                                .keys("Ctrl+Alt+F9")
                                .does(does(FormulaCommand::CalculateAll)),
                        ])
                    }),
            )
            .item(
                Button::new("calculate-now", "calculator", "Calculate Now")
                    .letters("B")
                    .keys("F9")
                    .help(match now.stale {
                        true => "Some results are older than your last changes. Bring the whole workbook up to date.",
                        false => "Work out all that waits, and what changes by itself, such as NOW and RAND.",
                    })
                    .on(now.stale)
                    .does(does(FormulaCommand::CalculateNow)),
            )
            .item(
                Button::new("calculate-sheet", "sheet", "Calculate Sheet")
                    .letters("J")
                    .keys("Shift+F9")
                    .help("Work out the formulas of this sheet only.")
                    .does(does(FormulaCommand::CalculateSheet)),
            )
    }
}
