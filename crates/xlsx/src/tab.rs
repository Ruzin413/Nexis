//! The color of a sheet's tab, and whether the sheet is hidden.

use ed_model::sheet::{SheetState, SheetTab};

use crate::Error;
use crate::styles::Palette;
use crate::workbook::Entry;
use crate::xml::{self, Node};

/// The color of the tab, from the elements of the sheet at `top`.
pub(crate) fn color(
    text: &str,
    top: &[Node],
    palette: &Palette,
    part: &str,
) -> Result<Option<u32>, Error> {
    let Some(node) = top.iter().find(|n| n.local == "sheetPr") else {
        return Ok(None);
    };
    let children = xml::children(text, node, part)?;
    let Some(color) = children.iter().find(|c| c.local == "tabColor") else {
        return Ok(None);
    };
    Ok(palette.color(&xml::tag_attrs(color.tag(text), part)?))
}

/// The `<tabColor>` for a color.
pub(crate) fn element(p: &str, color: Option<u32>) -> String {
    color.map_or(String::new(), |c| {
        format!("<{p}tabColor rgb=\"FF{:06X}\"/>", c & 0xFFFFFF)
    })
}

/// The `state` of a sheet in the workbook.
pub(crate) fn state(attrs: &[(String, String)]) -> SheetState {
    match xml::get(attrs, "state") {
        Some("hidden") => SheetState::Hidden,
        Some("veryHidden") => SheetState::VeryHidden,
        _ => SheetState::Shown,
    }
}

pub(crate) fn state_name(state: SheetState) -> Option<&'static str> {
    match state {
        SheetState::Shown => None,
        SheetState::Hidden => Some("hidden"),
        SheetState::VeryHidden => Some("veryHidden"),
    }
}

/// The sheet Excel starts with: `wanted`, or the first one that shows.
pub(crate) fn active(entries: &[Entry], wanted: usize) -> usize {
    let shown = |e: &Entry| e.state == SheetState::Shown;
    match entries.get(wanted) {
        Some(e) if shown(e) => wanted,
        _ => entries.iter().position(shown).unwrap_or(0),
    }
}

/// `views` without the mark of a selected sheet when the tab is hidden: with
/// it Excel changes the hidden sheet along with the one in front.
pub(crate) fn unselected(views: String, tab: &SheetTab) -> String {
    match tab.is_shown() {
        true => views,
        false => views
            .replace(" tabSelected=\"1\"", "")
            .replace(" tabSelected=\"true\"", ""),
    }
}
