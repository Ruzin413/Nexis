//! Spelling, thesaurus, statistics and accessibility of a spreadsheet.

use super::Shell;
use super::ribbon::{Button, Group, Small};
use crate::actions::{SheetCommand, SheetMoreCommand, SheetReview as R};

pub(super) fn review(command: R) -> SheetCommand {
    SheetCommand::More(SheetMoreCommand::Review(command))
}

impl Shell {
    pub(super) fn sheet_proof_group(&self) -> Group {
        let spelling = Button::new("spelling", "spell-check", "Spelling")
            .big()
            .keys("F7")
            .letters("S")
            .on(self.sheet_format.more.spelling)
            .help("Go through all misspelled words in the workbook, or in the selected cells.")
            .does(review(R::Spelling));
        let thesaurus = Button::new("thesaurus", "book-text", "Thesaurus")
            .keys("Shift+F7")
            .letters("E")
            .help("Other words that mean the same as the one in this cell.")
            .does(review(R::Thesaurus));
        let count = Button::new("statistics", "calculator", "Workbook Statistics")
            .letters("G")
            .help("How many sheets, cells with data, formulas and tables there are.")
            .does(review(R::Statistics));
        Group::new("proofing", "Proofing", "spell-check")
            .item(spelling)
            .rows([vec![Small::Button(thesaurus)], vec![Small::Button(count)]])
    }

    pub(super) fn sheet_access_group(&self) -> Group {
        Group::new("access", "Accessibility", "accessibility").item(
            Button::new("check-access", "accessibility", "Check Accessibility")
                .big()
                .letters("Y")
                .on(self.sheet_format.more.accessibility)
                .help("Find what is hard to use for people who listen to the workbook or do not see well, and mend it.")
                .does(review(R::Accessibility)),
        )
    }
}
