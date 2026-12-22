//! The Data tab of a spreadsheet. New buttons send `SheetCommand::Data`.

use super::Shell;
use super::ribbon::Group;

impl Shell {
    pub(super) fn sheet_data_groups(&self) -> Vec<Group> {
        vec![
            self.sheet_sort_group(),
            self.sheet_filter_group(),
            self.sheet_entries_group(),
        ]
    }
}
