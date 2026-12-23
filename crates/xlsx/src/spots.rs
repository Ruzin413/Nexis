//! Where the user was on a sheet when it was saved: the selected cells, and
//! how far it was scrolled.

use ed_model::sheet::{CellRef, Frozen, Sheet, Spot};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

use crate::Error;
use crate::parts::{active_pane, is_true, range, range_name};
use crate::refs;
use crate::xml::{self, Node};

/// Selected areas past this many are left out.
const MAX_AREAS: usize = 1000;

/// From the elements of a sheet at `top`.
pub(crate) fn read(text: &str, top: &[Node], part: &str) -> Result<Spot, Error> {
    let mut spot = Spot::default();
    let Some(views) = top.iter().find(|n| n.local == "sheetViews") else {
        return Ok(spot);
    };
    let views = xml::children(text, views, part)?;
    let Some(view) = views.iter().find(|n| n.local == "sheetView") else {
        return Ok(spot);
    };
    let attrs = xml::tag_attrs(view.tag(text), part)?;
    spot.selected = is_true(xml::get(&attrs, "tabSelected"));
    let mut corner = xml::get(&attrs, "topLeftCell").and_then(refs::parse_cell);
    let mut active = String::from("topLeft");
    let mut selections = Vec::new();
    for c in xml::children(text, view, part)? {
        match c.local.as_str() {
            "pane" => {
                let pane = xml::tag_attrs(c.tag(text), part)?;
                corner = match xml::get(&pane, "state") {
                    Some("frozen" | "frozenSplit") => {
                        let own = xml::get(&pane, "topLeftCell").and_then(refs::parse_cell);
                        own.or(corner)
                    }
                    // The parts of a split window have places of their own.
                    _ => None,
                };
                if let Some(name) = xml::get(&pane, "activePane") {
                    active = name.to_owned();
                }
            }
            // One for each of four panes is all there can be.
            "selection" if selections.len() < 4 => {
                selections.push(xml::tag_attrs(c.tag(text), part)?);
            }
            _ => {}
        }
    }
    spot.corner = corner.unwrap_or_default();
    let of = |s: &&Vec<(String, String)>| xml::get(s, "pane").unwrap_or("topLeft") == active;
    let Some(s) = selections.iter().find(of).or(selections.last()) else {
        return Ok(spot);
    };
    let cell = xml::get(s, "activeCell").and_then(refs::parse_cell);
    spot.active = cell.unwrap_or_default();
    let list = xml::get(s, "sqref").unwrap_or("").split_ascii_whitespace();
    let mut areas: Vec<_> = list.take(MAX_AREAS).filter_map(range).collect();
    let Some(main) = areas.iter().position(|a| a.contains(spot.active)) else {
        return Ok(spot);
    };
    areas[..=main].rotate_right(1);
    let one = CellRef {
        row: areas[0].bottom,
        col: areas[0].right,
    };
    if areas.len() > 1 || one != spot.active {
        spot.areas = areas;
    }
    Ok(spot)
}

/// Whether both leave the same in the sheet's part.
pub(crate) fn same(a: &Spot, b: &Spot) -> bool {
    let all = |s: &Spot| (s.active, s.corner, s.selected);
    all(a) == all(b) && a.areas == b.areas
}

/// `views` (a `<sheetViews>` element) with the selection and the place of
/// `model`.
pub(crate) fn write(views: &str, model: &Sheet, part: &str) -> Result<String, Error> {
    let root = xml::root(views, part)?;
    let list = xml::children(views, &root, part)?;
    let Some(view) = list.iter().find(|v| v.local == "sheetView") else {
        return Ok(views.to_owned());
    };
    let spot = &model.spot;
    let p = view.prefix.as_str();
    let Frozen { rows, cols } = model.frozen;
    let frozen = rows + cols > 0;
    let split = model.screen.split.filter(|s| !frozen && s.x + s.y > 0);
    let (across, down) = match split {
        Some(s) => (s.y > 0, s.x > 0),
        None => (rows > 0, cols > 0),
    };
    let attrs = xml::tag_attrs(view.tag(views), part)?;
    let old = xml::get(&attrs, "topLeftCell").and_then(refs::parse_cell);
    let old = old.unwrap_or_default();
    // Of what is frozen it says what is scrolled off for good.
    let first = CellRef {
        row: if rows > 0 { old.row } else { spot.corner.row },
        col: if cols > 0 { old.col } else { spot.corner.col },
    };
    let first = match split {
        Some(_) => xml::get(&attrs, "topLeftCell").map(str::to_owned),
        None => (first != CellRef::default()).then(|| refs::cell_name(first)),
    };
    let corner = refs::cell_name(CellRef {
        row: model
            .hidden_rows
            .next_free(spot.corner.row.max(rows))
            .min(MAX_ROWS - 1),
        col: model
            .hidden_cols
            .next_free(spot.corner.col.max(cols))
            .min(MAX_COLS - 1),
    });
    let mut pane = String::new();
    let mut rest = String::new();
    for c in xml::children(views, view, part)? {
        match c.local.as_str() {
            "pane" => {
                let mut set = vec![("activePane", Some(active_pane(across, down)))];
                if frozen {
                    set.push(("topLeftCell", Some(corner.as_str())));
                }
                pane = xml::set_attrs(c.tag(views), &set, part)?;
                if !c.tag(views).ends_with("/>") {
                    pane += &views[c.tag_end..c.end];
                }
            }
            "selection" => {}
            _ => rest += &views[c.range()],
        }
    }
    let mut selection = format!("<{p}selection");
    if across || down {
        selection += &format!(" pane=\"{}\"", active_pane(across, down));
    }
    let cell = refs::cell_name(spot.active);
    let areas: Vec<String> = spot.areas.iter().take(MAX_AREAS).map(range_name).collect();
    let areas = match areas.is_empty() {
        true => cell.clone(),
        false => areas.join(" "),
    };
    selection += &format!(" activeCell=\"{cell}\" sqref=\"{areas}\"/>");
    let set = [
        ("topLeftCell", first.as_deref()),
        ("tabSelected", spot.selected.then_some("1")),
    ];
    let tag = xml::set_attrs(view.tag(views), &set, part)?;
    let tag = tag.trim_end_matches("/>").trim_end_matches('>');
    let new = format!("{tag}>{pane}{selection}{rest}</{p}sheetView>");
    Ok(xml::splice(views, vec![(view.range(), new)]))
}
