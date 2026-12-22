//! Groups of rows and columns, as the file has them: a level on every row
//! and column, and a mark on the ones beside a folded group.

use ed_model::sheet::{MAX_LEVEL, Outline, OutlineAxis, Run, Sheet};

use crate::Error;
use crate::parts::{RowShape, is_true};
use crate::xml::{self, Node};

pub(crate) fn level(v: Option<&str>) -> u8 {
    v.and_then(|v| v.trim().parse().ok())
        .map_or(0, |l: u8| l.min(MAX_LEVEL))
}

/// Takes in the rows as they are listed, in order.
pub(crate) fn rows(listed: &[(u32, RowShape)], axis: &mut OutlineAxis) {
    let mut next = 0;
    for (row, shape) in listed {
        if *row < next {
            continue;
        }
        add(axis, *row, *row, shape.level, shape.folded);
        next = row + 1;
    }
}

pub(crate) fn add(axis: &mut OutlineAxis, first: u32, last: u32, level: u8, folded: bool) {
    if level > 0 {
        axis.levels.set(first, last, Some(level));
    }
    if folded {
        axis.folded.set(first, last, Some(()));
    }
}

/// On which side of the groups the totals are.
pub(crate) fn sides(
    text: &str,
    top: &[Node],
    outline: &mut Outline,
    part: &str,
) -> Result<(), Error> {
    let Some(node) = top.iter().find(|n| n.local == "sheetPr") else {
        return Ok(());
    };
    for c in xml::children(text, node, part)? {
        if c.local == "outlinePr" {
            let attrs = xml::tag_attrs(c.tag(text), part)?;
            let after = |name| xml::get(&attrs, name).is_none_or(|v| is_true(Some(v)));
            outline.rows.after = after("summaryBelow");
            outline.cols.after = after("summaryRight");
        }
    }
    Ok(())
}

pub(crate) fn same_sides(a: &Outline, b: &Outline) -> bool {
    a.rows.after == b.rows.after && a.cols.after == b.cols.after
}

/// The `<outlinePr>` for a sheet; `old` is the tag it replaces.
pub(crate) fn element(
    p: &str,
    old: Option<&str>,
    outline: &Outline,
    part: &str,
) -> Result<String, Error> {
    let bare = format!("<{p}outlinePr/>");
    let side = |after: bool| (!after).then_some("0");
    let changes = [
        ("summaryBelow", side(outline.rows.after)),
        ("summaryRight", side(outline.cols.after)),
    ];
    xml::set_attrs(old.unwrap_or(&bare), &changes, part)
}

/// The rows that have to be listed for their groups.
pub(crate) fn special(model: &Sheet) -> impl Iterator<Item = u32> + '_ {
    let rows = &model.outline.rows;
    let all = |first, last| first..=last;
    let levels = rows.levels.runs().iter().map(|r| (r.first, r.last));
    let marks = rows
        .folded
        .runs()
        .iter()
        .map(|r: &Run<()>| (r.first, r.last));
    levels.chain(marks).flat_map(move |(a, b)| all(a, b))
}

/// The attributes of a row or column for its groups.
pub(crate) fn attrs(level: u8, folded: bool) -> [(&'static str, Option<String>); 2] {
    [
        ("outlineLevel", (level > 0).then(|| level.to_string())),
        ("collapsed", folded.then(|| "1".to_owned())),
    ]
}
