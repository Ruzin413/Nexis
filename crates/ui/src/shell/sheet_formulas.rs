//! The Formulas tab of a spreadsheet. New buttons send
//! `SheetCommand::Formula`.

use super::Shell;
use super::ribbon::{Act, Button, Group};
use crate::actions::{AutoSum, SheetCommand};

impl Shell {
    pub(super) fn sheet_formulas_groups(&self) -> Vec<Group> {
        vec![
            Group::new("functions", "Functions", "sigma").item(
                Button::new("sum-big", "sigma", "AutoSum")
                    .big()
                    .letters("U")
                    .keys("Alt+=")
                    .help("Add up the numbers above or beside this cell.")
                    .does(Act::send(AutoSum)),
            ),
            Group::new("names-group", "Names", "tag").item(
                Button::new("names", "tag", "Names")
                    .big()
                    .letters("N")
                    .keys("Ctrl+F3")
                    .help("Give cells a name, and see all names of this workbook.")
                    .does(SheetCommand::Names),
            ),
        ]
    }
}
