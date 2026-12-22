//! Tables: a part for each, which the sheet lists.

use std::collections::HashSet;

use ed_model::sheet::{CellRef, Sheet, Table, TableColumn, Total, Workbook, same_name};
use ed_opc::Package;

use crate::formulas::{SheetFormulas, shown};
use crate::links::{self, Links};
use crate::parts::{filter_xml, is_true, range, range_name, read_filter};
use crate::workbook::RELS_NS;
use crate::xml::{self, Node, escape_attr, escape_text};
use crate::{Error, MAIN_NS, replace};

const TABLE_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";

const ORDER: &[&str] = &[
    "autoFilter",
    "sortState",
    "tableColumns",
    "tableStyleInfo",
    "extLst",
];

/// A table as it is in the file.
#[derive(Clone, Debug)]
pub(crate) struct FileTable {
    link: String,
    part: String,
    table: Table,
}

/// The tables of a sheet.
pub(crate) fn read(package: &Package, sheet: &str) -> Result<Vec<FileTable>, Error> {
    let mut out = Vec::new();
    for r in package.relationships(Some(sheet))? {
        if r.external || !r.rel_type.ends_with("/table") {
            continue;
        }
        let part = ed_opc::resolve_target(Some(sheet), &r.target)?;
        let Some(bytes) = package.part(&part) else {
            continue;
        };
        if let Some(table) = read_table(xml::utf8(bytes, &part)?, &part)? {
            out.push(FileTable {
                link: r.id,
                part,
                table,
            });
        }
    }
    Ok(out)
}

/// Puts the tables on their sheets. One that contradicts itself or another
/// is left out and stays in the file as it is.
pub(crate) fn place(workbook: &mut Workbook, sheets: &mut [Vec<FileTable>]) {
    let (mut names, mut ids) = (HashSet::new(), HashSet::new());
    for (sheet, list) in workbook.sheets.iter_mut().zip(sheets) {
        list.retain_mut(|t| {
            let new = &t.table;
            let apart = |o: &Table| !o.range.intersects(&new.range);
            let fits = new.is_valid()
                && !names.contains(&new.name.to_lowercase())
                && sheet.tables.iter().all(apart)
                && workbook
                    .names
                    .iter()
                    .all(|n| !same_name(&n.name, &new.name));
            if fits {
                names.insert(new.name.to_lowercase());
                if !ids.insert(new.id) {
                    t.table.id = (1..).find(|id| ids.insert(*id)).unwrap_or(new.id);
                }
                sheet.tables.push(t.table.clone());
            }
            fits
        });
    }
}

fn read_table(text: &str, part: &str) -> Result<Option<Table>, Error> {
    let root = xml::root(text, part)?;
    let attrs = xml::tag_attrs(root.tag(text), part)?;
    let number = |name: &str, or: u32| {
        let v = xml::get(&attrs, name).and_then(|v| v.trim().parse().ok());
        v.unwrap_or(or)
    };
    let name = xml::get(&attrs, "displayName").or(xml::get(&attrs, "name"));
    let (Some(name), Some(range)) = (name, xml::get(&attrs, "ref").and_then(range)) else {
        return Ok(None);
    };
    let mut table = Table {
        id: number("id", 0),
        name: xml::decode_xstring(name),
        range,
        header: number("headerRowCount", 1) > 0,
        totals: number("totalsRowCount", 0) > 0,
        ..Table::default()
    };
    for node in xml::children(text, &root, part)? {
        match node.local.as_str() {
            "autoFilter" => table.filter = read_filter(text, &node, part)?.map(Box::new),
            "tableColumns" => {
                for column in xml::children(text, &node, part)? {
                    table.columns.push(read_column(text, &column, part)?);
                }
            }
            "tableStyleInfo" => {
                let attrs = xml::tag_attrs(node.tag(text), part)?;
                let on = |name| is_true(xml::get(&attrs, name));
                table.style = xml::get(&attrs, "name").map(str::to_owned);
                table.first_col = on("showFirstColumn");
                table.last_col = on("showLastColumn");
                table.row_stripes = on("showRowStripes");
                table.col_stripes = on("showColumnStripes");
            }
            _ => {}
        }
    }
    Ok(Some(table))
}

fn read_column(text: &str, node: &Node, part: &str) -> Result<TableColumn, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let get = |name| xml::get(&attrs, name);
    let mut column = TableColumn {
        id: get("id").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        name: xml::decode_xstring(get("name").unwrap_or_default()).replace("\r\n", "\n"),
        ..TableColumn::default()
    };
    let mut custom = None;
    for child in xml::children(text, node, part)? {
        let formula = match child.local.as_str() {
            "calculatedColumnFormula" => &mut column.formula,
            "totalsRowFormula" => &mut custom,
            _ => continue,
        };
        *formula = Some(shown(xml::element_text(text, &child, part)?));
    }
    column.total = match get("totalsRowFunction") {
        Some("sum") => Total::Sum,
        Some("average") => Total::Average,
        Some("count") => Total::Count,
        Some("countNums") => Total::CountNumbers,
        Some("min") => Total::Min,
        Some("max") => Total::Max,
        Some("stdDev") => Total::StdDev,
        Some("var") => Total::Var,
        Some("custom") => custom.map_or(Total::None, Total::Custom),
        _ => match get("totalsRowLabel") {
            Some(label) => Total::Label(xml::decode_xstring(label)),
            None => Total::None,
        },
    };
    Ok(column)
}

fn function(total: &Total) -> Option<&'static str> {
    Some(match total {
        Total::None | Total::Label(_) => return None,
        Total::Average => "average",
        Total::Count => "count",
        Total::CountNumbers => "countNums",
        Total::Max => "max",
        Total::Min => "min",
        Total::StdDev => "stdDev",
        Total::Sum => "sum",
        Total::Var => "var",
        Total::Custom(_) => "custom",
    })
}

/// Brings the tables of a sheet to what `model` says.
pub(crate) fn write(
    package: &mut Package,
    sheet: &str,
    old: &[FileTable],
    model: &Sheet,
    formulas: SheetFormulas<'_>,
    links: &mut Links,
) -> Result<(), Error> {
    let lost = |t: &Table| lost_totals(model, t).next().is_some();
    let checked: Vec<Table>;
    let model = match model.tables.iter().any(lost) {
        true => {
            checked = model.tables.iter().map(|t| with_totals(model, t)).collect();
            &checked
        }
        false => &model.tables,
    };
    let kept = |t: &&FileTable| model.iter().any(|m| m.id == t.table.id);
    let gone: Vec<String> = old
        .iter()
        .filter(|t| !kept(t))
        .map(|t| t.link.clone())
        .collect();
    let mut listed = !gone.is_empty();
    links::unlink(package, sheet, &gone)?;
    for table in model {
        let old = old.iter().find(|t| t.table.id == table.id);
        if old.is_some_and(|t| t.table == *table) {
            continue;
        }
        match old {
            Some(old) => {
                let bytes = package
                    .part(&old.part)
                    .ok_or(Error::Missing("table part"))?;
                let text = xml::utf8(bytes, &old.part)?;
                let new = table_xml(text, table, Some(&old.table), formulas, &old.part)?;
                replace(package, &old.part, TABLE_CT, new)?;
            }
            None => {
                let part = links::free_name(package, "/xl/tables/table", ".xml");
                let empty = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<table xmlns=\"{MAIN_NS}\"></table>"
                );
                let new = table_xml(&empty, table, None, formulas, &part)?;
                package.set_part(&part, TABLE_CT, new)?;
                links::link(package, sheet, &part, "table")?;
                listed = true;
            }
        }
    }
    if listed {
        let ids = package.relationships(Some(sheet))?.into_iter();
        let ids: Vec<String> = ids
            .filter(|r| r.rel_type.ends_with("/table"))
            .map(|r| format!("<tablePart r:id=\"{}\"/>", escape_attr(&r.id)))
            .collect();
        let element = match ids.is_empty() {
            true => String::new(),
            false => format!(
                "<tableParts xmlns=\"{MAIN_NS}\" xmlns:r=\"{RELS_NS}\" count=\"{}\">{}</tableParts>",
                ids.len(),
                ids.concat()
            ),
        };
        links.push(("tableParts", element));
    }
    Ok(())
}

/// Columns whose total is a formula that its cell does not have. Excel
/// crashes when it opens a file with one.
fn lost_totals<'a>(sheet: &'a Sheet, t: &'a Table) -> impl Iterator<Item = usize> + 'a {
    let columns = t.columns.iter().enumerate().filter(|_| t.totals);
    let custom = columns.filter(|(_, c)| matches!(c.total, Total::Custom(_)));
    let cell = |i: usize| CellRef {
        row: t.range.bottom,
        col: t.range.left + i as u32,
    };
    custom.map(|(i, _)| i).filter(move |i| {
        let cell = sheet.cells.get(&cell(*i));
        cell.is_none_or(|c| c.formula.is_none())
    })
}

fn with_totals(sheet: &Sheet, t: &Table) -> Table {
    let mut out = t.clone();
    for i in lost_totals(sheet, t) {
        out.columns[i].total = Total::None;
    }
    out
}

fn table_xml(
    text: &str,
    table: &Table,
    old: Option<&Table>,
    formulas: SheetFormulas<'_>,
    part: &str,
) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let p = root.prefix.as_str();
    let children = xml::children(text, &root, part)?;
    let mut edits = Vec::new();
    let name = xml::encode_xstring(&table.name);
    let id = table.id.to_string();
    let area = range_name(&table.range);
    // Excel remembers that a total row was there before.
    let was = table.totals || table.columns.iter().any(|c| c.total != Total::None);
    let tag = xml::set_attrs(
        root.tag(text),
        &[
            ("id", Some(&id)),
            ("name", Some(&name)),
            ("displayName", Some(&name)),
            ("ref", Some(&area)),
            ("headerRowCount", (!table.header).then_some("0")),
            ("totalsRowCount", table.totals.then_some("1")),
            ("totalsRowShown", (!was).then_some("0")),
        ],
        part,
    )?;
    edits.push((root.start..root.tag_end, xml::open_tag(&tag)));
    let mut put = |name: &str, new: String| {
        let there = children.iter().find(|n| n.local == name);
        match there {
            Some(n) => edits.push((n.range(), new)),
            None => {
                let at = xml::insert_at(&root, &children, ORDER, name);
                edits.push((at..at, new));
            }
        }
    };
    if old.is_none_or(|o| o.filter != table.filter) {
        let filter = table.filter.as_ref();
        put(
            "autoFilter",
            filter.map_or(String::new(), |f| filter_xml(p, f)),
        );
    }
    if old.is_some_and(|o| o.range != table.range) {
        // The order the rows were sorted by is for the old range.
        put("sortState", String::new());
    }
    let columns = children.iter().find(|n| n.local == "tableColumns");
    let columns = columns.map(|n| xml::children(text, n, part)).transpose()?;
    let columns = columns.unwrap_or_default();
    let mut list = format!("<{p}tableColumns count=\"{}\">", table.columns.len());
    for (i, c) in table.columns.iter().enumerate() {
        let before = old.and_then(|o| {
            let i = o.columns.iter().position(|o| o.id == c.id)?;
            Some((columns.get(i)?, &o.columns[i]))
        });
        match before {
            Some((node, o)) if o == c => list += &text[node.range()],
            before => {
                let col = table.range.left + i as u32;
                let node = before.map(|b| b.0);
                list += &column_xml(text, node, table, c, col, p, formulas, part)?;
            }
        }
    }
    put("tableColumns", list + &format!("</{p}tableColumns>"));
    let same = old.is_some_and(|o| {
        let look = |t: &Table| (t.first_col, t.last_col, t.row_stripes, t.col_stripes);
        o.style == table.style && look(o) == look(table)
    });
    if !same {
        let on = u8::from;
        let name = table.style.as_ref();
        let name = name.map_or(String::new(), |s| format!(" name=\"{}\"", escape_attr(s)));
        put(
            "tableStyleInfo",
            format!(
                "<{p}tableStyleInfo{name} showFirstColumn=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" showColumnStripes=\"{}\"/>",
                on(table.first_col),
                on(table.last_col),
                on(table.row_stripes),
                on(table.col_stripes)
            ),
        );
    }
    let closed = text[..root.tag_end].ends_with("/>");
    let new = xml::splice(text, edits);
    Ok(match closed {
        true => new + &format!("</{p}table>"),
        false => new,
    })
}

#[allow(clippy::too_many_arguments)]
fn column_xml(
    text: &str,
    old: Option<&Node>,
    table: &Table,
    column: &TableColumn,
    col: u32,
    p: &str,
    formulas: SheetFormulas<'_>,
    part: &str,
) -> Result<String, Error> {
    let bare = format!("<{p}tableColumn/>");
    let id = column.id.to_string();
    // A break in a name is written as an escape here, but not in its cell.
    let encoded = |s: &str| xml::encode_xstring(s).replace('\n', "_x000a_");
    let name = encoded(&column.name);
    let label = match &column.total {
        Total::Label(l) => Some(encoded(l)),
        _ => None,
    };
    let tag = xml::set_attrs(
        old.map_or(bare.as_str(), |n| n.tag(text)),
        &[
            ("id", Some(&id)),
            ("name", Some(&name)),
            ("totalsRowLabel", label.as_deref()),
            ("totalsRowFunction", function(&column.total)),
        ],
        part,
    )?;
    let mut body = String::new();
    let mut formula = |name: &str, f: &str, row: u32| {
        let f = formulas.text(f, CellRef { row, col });
        body += &format!("<{p}{name}>{}</{p}{name}>", escape_text(&f));
    };
    if let Some(f) = &column.formula {
        formula("calculatedColumnFormula", f, table.data().top);
    }
    if let Total::Custom(f) = &column.total {
        formula("totalsRowFormula", f, table.range.bottom);
    }
    if let Some(old) = old {
        for n in xml::children(text, old, part)? {
            if !matches!(
                n.local.as_str(),
                "calculatedColumnFormula" | "totalsRowFormula"
            ) {
                body += &text[n.range()];
            }
        }
    }
    if body.is_empty() {
        let tag = xml::open_tag(&tag);
        return Ok(format!("{}/>", tag.trim_end_matches('>')));
    }
    Ok(format!("{}{body}</{p}tableColumn>", xml::open_tag(&tag)))
}
