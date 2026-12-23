//! The `<scenarios>` of a worksheet.

use ed_model::sheet::{Scenario, Scenarios};

use crate::links::Links;
use crate::parts::{is_true, range, range_name};
use crate::xml::{self, Node, escape_attr};
use crate::{Error, MAIN_NS};

pub(crate) fn read(text: &str, top: &[Node], part: &str) -> Result<Scenarios, Error> {
    let mut out = Scenarios::default();
    let Some(node) = top.iter().find(|n| n.local == "scenarios") else {
        return Ok(out);
    };
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let results = xml::get(&attrs, "sqref").unwrap_or("");
    out.results = results.split_whitespace().filter_map(range).collect();
    let shown = xml::get(&attrs, "show").and_then(|s| s.parse::<usize>().ok());
    for s in xml::children(text, node, part)? {
        let attrs = xml::tag_attrs(s.tag(text), part)?;
        let own = |name| xml::get(&attrs, name).unwrap_or("").to_owned();
        let mut scenario = Scenario {
            name: own("name"),
            note: own("comment"),
            user: own("user"),
            cells: Vec::new(),
            locked: is_true(xml::get(&attrs, "locked")),
            hidden: is_true(xml::get(&attrs, "hidden")),
        };
        for c in xml::children(text, &s, part)? {
            let attrs = xml::tag_attrs(c.tag(text), part)?;
            let at = xml::get(&attrs, "r").and_then(range);
            let gone = is_true(xml::get(&attrs, "deleted"));
            if let Some(at) = at.filter(|_| !gone) {
                let at = ed_model::sheet::CellRef {
                    row: at.top,
                    col: at.left,
                };
                let value = xml::get(&attrs, "val").unwrap_or("").to_owned();
                scenario.cells.push((at, value));
            }
        }
        out.list.push(scenario);
        // One that Excel would not take either is left out.
        if !out.is_valid() {
            out.list.pop();
        }
    }
    out.shown = shown.filter(|s| *s < out.list.len());
    Ok(out)
}

/// Replaces the scenarios of a sheet unless they are the `old` ones.
pub(crate) fn write(old: &Scenarios, new: &Scenarios, links: &mut Links) {
    if old == new {
        return;
    }
    let mut body = String::new();
    if !new.list.is_empty() {
        body = format!("<scenarios xmlns=\"{MAIN_NS}\"");
        if let Some(shown) = new.shown {
            body += &format!(" current=\"{shown}\" show=\"{shown}\"");
        }
        if !new.results.is_empty() {
            let names: Vec<String> = new.results.iter().map(range_name).collect();
            body += &format!(" sqref=\"{}\"", names.join(" "));
        }
        body += ">";
    }
    for s in &new.list {
        body += &format!("<scenario name=\"{}\"", escape_attr(&s.name));
        for (name, on) in [("locked", s.locked), ("hidden", s.hidden)] {
            if on {
                body += &format!(" {name}=\"1\"");
            }
        }
        body += &format!(" count=\"{}\"", s.cells.len());
        for (name, value) in [("user", &s.user), ("comment", &s.note)] {
            if !value.is_empty() {
                body += &format!(" {name}=\"{}\"", escape_attr(value));
            }
        }
        body += ">";
        for (at, value) in &s.cells {
            let cell = range_name(&(*at).into());
            body += &format!("<inputCells r=\"{cell}\" val=\"{}\"/>", escape_attr(value));
        }
        body += "</scenario>";
    }
    if !body.is_empty() {
        body += "</scenarios>";
    }
    links.push(("scenarios", body));
}
