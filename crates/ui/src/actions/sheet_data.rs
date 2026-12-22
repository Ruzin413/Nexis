//! Commands of the Data tab of a spreadsheet.

#[derive(Clone, Debug, PartialEq)]
pub enum DataCommand {
    AdvancedFilter,
    TextToColumns,
    FlashFill,
    RemoveDuplicates,
    GoalSeek,
    /// Puts the selected rows or columns into a group.
    Group,
    Ungroup,
    ClearGroups,
    Subtotal,
    /// Opens the group at the cell.
    ShowDetail,
    HideDetail,
}
