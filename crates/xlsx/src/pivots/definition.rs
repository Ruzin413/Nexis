//! The arrangement of a pivot table: a part for each, which its sheet links
//! to.

use std::collections::HashMap;
use std::sync::Arc;

use ed_model::sheet::{
    CellRange, CellValue, LineKind, Pivot, PivotAxis, PivotField, PivotForm, PivotGroup,
    PivotLayout, PivotLine, PivotSort, PivotValue, ShowAs, Summary,
};

use super::cache::{Cache, Key};
use crate::Error;
use crate::parts::{is_true, range, range_name};
use crate::xml::{self, Node, escape_attr};

/// Stands where a folded group has no item for the next field.
const NO_ITEM: usize = 1_048_832;

const ORDER: &[&str] = &[
    "location",
    "pivotFields",
    "rowFields",
    "rowItems",
    "colFields",
    "colItems",
    "pageFields",
    "dataFields",
    "formats",
    "conditionalFormats",
    "chartFormats",
    "pivotHierarchies",
    "pivotTableStyleInfo",
    "filters",
    "rowHierarchiesUsage",
    "colHierarchiesUsage",
    "extLst",
];

const NEW: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<pivotTableDefinition xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
    "applyNumberFormats=\"0\" applyBorderFormats=\"0\" applyFontFormats=\"0\" ",
    "applyPatternFormats=\"0\" applyAlignmentFormats=\"0\" applyWidthHeightFormats=\"1\" ",
    "dataCaption=\"Values\" updatedVersion=\"8\" minRefreshableVersion=\"3\" ",
    "useAutoFormatting=\"1\" itemPrintTitles=\"1\" createdVersion=\"6\" indent=\"0\" ",
    "multipleFieldFilters=\"0\"><extLst>",
    "<ext uri=\"{962EF5D1-5CA2-4c93-8EF4-DBF5C05439D2}\" ",
    "xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\">",
    "<x14:pivotTableDefinition hideValuesRow=\"1\"/></ext></extLst></pivotTableDefinition>"
);

const SUMMARIES: [(Summary, &str); 11] = [
    (Summary::Sum, "sum"),
    (Summary::Count, "count"),
    (Summary::Average, "average"),
    (Summary::Max, "max"),
    (Summary::Min, "min"),
    (Summary::Product, "product"),
    (Summary::CountNumbers, "countNums"),
    (Summary::StdDev, "stdDev"),
    (Summary::StdDevP, "stdDevp"),
    (Summary::Var, "var"),
    (Summary::VarP, "varp"),
];

const SHOWN_AS: [(ShowAs, &str); 4] = [
    (ShowAs::Value, "normal"),
    (ShowAs::PercentOfTotal, "percentOfTotal"),
    (ShowAs::PercentOfRow, "percentOfRow"),
    (ShowAs::PercentOfColumn, "percentOfCol"),
];

type Attrs = Vec<(String, String)>;

struct Reading<'a> {
    text: &'a str,
    part: &'a str,
    pivot: Pivot,
    /// For every field, what its items stand for, in the order of the file.
    items: Vec<Vec<CellValue>>,
}

impl Reading<'_> {
    fn attrs(&self, node: &Node) -> Result<Attrs, Error> {
        xml::tag_attrs(node.tag(self.text), self.part)
    }

    fn children(&self, node: &Node) -> Result<Vec<Node>, Error> {
        xml::children(self.text, node, self.part)
    }

    fn lock(&mut self, why: &str) {
        self.pivot.locked.get_or_insert_with(|| why.to_owned());
    }
}

/// Reads a pivot table. `None` when it does not say where it is.
pub(super) fn read(
    text: &str,
    cache: &Cache,
    format: &dyn Fn(u32) -> String,
    date1904: bool,
    part: &str,
) -> Result<Option<Pivot>, Error> {
    let root = xml::root(text, part)?;
    let attrs = xml::tag_attrs(root.tag(text), part)?;
    let on = |name: &str, or: bool| xml::get(&attrs, name).map_or(or, |v| is_true(Some(v)));
    let own = |name: &str| xml::get(&attrs, name).map(xml::decode_xstring);
    let mut r = Reading {
        text,
        part,
        pivot: Pivot {
            name: own("name").unwrap_or_default(),
            source: cache.source.clone(),
            fields: cache.fields.clone(),
            cache: cache.data.clone(),
            locked: cache.locked.clone(),
            // "Row" means the row of totals here, not the totals of the rows.
            row_total: on("rowGrandTotals", true),
            col_total: on("colGrandTotals", true),
            row_caption: own("rowHeaderCaption"),
            col_caption: own("colHeaderCaption"),
            total_caption: own("grandTotalCaption"),
            ..Pivot::default()
        },
        items: vec![Vec::new(); cache.fields.len()],
    };
    let odd = own("missingCaption").is_some_and(|c| !c.is_empty())
        || on("showError", false)
        || !on("showMissing", true)
        || !on("showHeaders", true)
        || on("gridDropZones", false)
        || on("pageOverThenDown", false)
        || xml::get(&attrs, "pageWrap").is_some_and(|v| v != "0")
        || on("mergeItem", false);
    if odd {
        r.lock("It has an unusual layout.");
    }
    let children = xml::children(text, &root, part)?;
    let find = |name: &str| children.iter().find(|n| n.local == name);
    let Some(location) = find("location") else {
        return Ok(None);
    };
    let place = r.attrs(location)?;
    let Some(area) = xml::get(&place, "ref").and_then(range) else {
        return Ok(None);
    };
    r.pivot.range = area;
    let count = |name| {
        xml::get(&place, name)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1)
    };
    let head = (count("firstDataRow"), count("firstDataCol"));
    if let Some(node) = find("pivotFields") {
        for (i, f) in r.children(node)?.iter().enumerate() {
            read_field(&mut r, i, f, date1904)?;
        }
    }
    for (name, rows) in [("rowFields", true), ("colFields", false)] {
        let Some(node) = find(name) else { continue };
        let mut axis = Vec::new();
        for f in r.children(node)? {
            let x = xml::get(&r.attrs(&f)?, "x").and_then(|v| v.parse::<i64>().ok());
            axis.push(match x.map(usize::try_from) {
                Some(Ok(f)) if f < r.pivot.fields.len() => PivotAxis::Field(f),
                Some(Err(_)) => PivotAxis::Values,
                _ => return Ok(None),
            });
        }
        match rows {
            true => r.pivot.rows = axis,
            false => r.pivot.cols = axis,
        }
    }
    if let Some(node) = find("pageFields") {
        for f in r.children(node)? {
            let attrs = r.attrs(&f)?;
            let get = |name| xml::get(&attrs, name).and_then(|v| v.parse::<usize>().ok());
            let Some(field) = get("fld").filter(|f| *f < r.pivot.fields.len()) else {
                return Ok(None);
            };
            if let Some(item) = get("item") {
                match r.items[field].get(item) {
                    Some(v) => r.pivot.fields[field].chosen = Some(v.clone()),
                    None => r.lock("A filter is not in its data."),
                }
            }
            r.pivot.filters.push(field);
        }
    }
    if let Some(node) = find("dataFields") {
        for f in r.children(node)? {
            if !read_value(&mut r, &f, format)? {
                return Ok(None);
            }
        }
    }
    if r.pivot.values.len() > 1
        && !r.pivot.rows.contains(&PivotAxis::Values)
        && !r.pivot.cols.contains(&PivotAxis::Values)
    {
        r.pivot.cols.push(PivotAxis::Values);
    }
    read_form(&mut r, &attrs);
    if let Some(node) = find("filters")
        && !r.children(node)?.is_empty()
    {
        r.lock("Its items are filtered by their labels or values.");
    }
    if let Some(node) = find("pivotTableStyleInfo") {
        let attrs = r.attrs(node)?;
        let on = |name| is_true(xml::get(&attrs, name));
        r.pivot.style = xml::get(&attrs, "name").map(str::to_owned);
        r.pivot.row_headers = on("showRowHeaders");
        r.pivot.col_headers = on("showColHeaders");
        r.pivot.row_stripes = on("showRowStripes");
        r.pivot.col_stripes = on("showColStripes");
    }
    let rows = read_lines(&r, find("rowItems"), true)?;
    let cols = read_lines(&r, find("colItems"), false)?;
    r.pivot.layout = Arc::new(PivotLayout {
        header_rows: head.0,
        header_cols: head.1,
        rows,
        cols,
    });
    Ok(Some(r.pivot))
}

fn read_field(r: &mut Reading<'_>, i: usize, node: &Node, date1904: bool) -> Result<(), Error> {
    let attrs = r.attrs(node)?;
    let get = |name: &str| xml::get(&attrs, name);
    let on = |name: &str, or: bool| get(name).map_or(or, |v| is_true(Some(v)));
    if i >= r.pivot.fields.len() {
        r.lock("Its fields do not fit its data.");
        return Ok(());
    }
    let grouped = r.pivot.fields[i].group != PivotGroup::None;
    let groups = r.pivot.groups(i, date1904);
    let listed: Vec<CellValue> = match grouped {
        true => groups.into_iter().map(|g| g.0).collect(),
        false => {
            let column = r.pivot.cache.columns.get(i);
            column.map(|c| c.items.clone()).unwrap_or_default()
        }
    };
    let used = get("axis").is_some();
    let odd = [
        "sum", "countA", "avg", "max", "min", "product", "count", "stdDev", "stdDevP", "var",
        "varP",
    ];
    let odd = odd.iter().any(|n| on(&format!("{n}Subtotal"), false))
        || !on("subtotalTop", true)
        || on("showAll", true)
        || on("insertBlankRow", false)
        || on("insertPageBreak", false);
    if used && odd {
        r.lock("A field has unusual subtotals or shows items without data.");
    }
    if on("measureFilter", false) || get("rankBy").is_some() || on("autoShow", false) {
        r.lock("A field shows only its first or last items.");
    }
    let mut sort = PivotSort {
        descending: get("sortType") == Some("descending"),
        by_value: None,
    };
    let (mut hidden, mut collapsed) = (Vec::new(), Vec::new());
    let mut items = Vec::new();
    for child in r.children(node)? {
        match child.local.as_str() {
            "items" => {
                for item in r.children(&child)? {
                    let attrs = r.attrs(&item)?;
                    let kind = xml::get(&attrs, "t").unwrap_or("data");
                    if kind != "data" {
                        continue;
                    }
                    let x = xml::get(&attrs, "x").and_then(|v| v.parse::<usize>().ok());
                    let Some(v) = x.and_then(|x| listed.get(x)) else {
                        if used {
                            r.lock("Its items do not fit its data.");
                        }
                        items.push(CellValue::Empty);
                        continue;
                    };
                    if xml::get(&attrs, "n").is_some() && used {
                        r.lock("An item has another name than in its data.");
                    }
                    if is_true(xml::get(&attrs, "h")) {
                        hidden.push(v.clone());
                    }
                    if xml::get(&attrs, "sd").is_some_and(|v| !is_true(Some(v))) {
                        collapsed.push(v.clone());
                    }
                    items.push(v.clone());
                }
            }
            "autoSortScope" => {
                // The place of the value it is sorted by.
                let mut scope = child.clone();
                for name in ["pivotArea", "references", "reference", "x"] {
                    let next = r.children(&scope)?.into_iter().filter(|n| n.local == name);
                    let mut next: Vec<Node> = next.collect();
                    if next.len() != 1 {
                        r.lock("A field is sorted by a single row or column.");
                        break;
                    }
                    scope = next.remove(0);
                }
                if scope.local == "x" {
                    let v = xml::get(&r.attrs(&scope)?, "v").and_then(|v| v.parse().ok());
                    sort.by_value = Some(v.unwrap_or(0));
                }
            }
            _ => {}
        }
    }
    if !grouped && !items.is_empty() && sort == PivotSort::default() {
        let known = r.pivot.items(i, date1904);
        if items.len() == known.len() && items != known {
            r.pivot.fields[i].order = items.clone();
        }
    }
    let f = &mut r.pivot.fields[i];
    f.caption = get("name").map(xml::decode_xstring);
    f.subtotal = on("defaultSubtotal", true);
    f.sort = sort;
    f.hidden = hidden;
    f.collapsed = collapsed;
    r.items[i] = items;
    Ok(())
}

/// `false` for a value without a field.
fn read_value(
    r: &mut Reading<'_>,
    node: &Node,
    format: &dyn Fn(u32) -> String,
) -> Result<bool, Error> {
    let attrs = r.attrs(node)?;
    let get = |name: &str| xml::get(&attrs, name);
    let field = get("fld").and_then(|v| v.parse::<usize>().ok());
    let Some(field) = field.filter(|f| *f < r.pivot.fields.len()) else {
        return Ok(false);
    };
    let summary = get("subtotal").unwrap_or("sum");
    let summary = SUMMARIES.iter().find(|s| s.1 == summary);
    let show = get("showDataAs").unwrap_or("normal");
    let show = SHOWN_AS.iter().find(|s| s.1 == show);
    let extended = r.children(node)?.iter().any(|n| n.local == "extLst");
    if summary.is_none() || show.is_none() || extended {
        r.lock("It shows values in a way that is not calculated here.");
    }
    let show = show.map_or(ShowAs::Value, |s| s.0);
    let number_format = get("numFmtId").and_then(|v| v.parse::<u32>().ok());
    // What shares have anyway.
    let number_format = number_format.filter(|f| show == ShowAs::Value || *f != 10);
    r.pivot.values.push(PivotValue {
        field,
        name: xml::decode_xstring(get("name").unwrap_or_default()),
        summary: summary.map_or(Summary::Sum, |s| s.0),
        show,
        number_format: number_format.map(format),
    });
    Ok(true)
}

fn read_form(r: &mut Reading<'_>, attrs: &Attrs) {
    let on = |attrs: &Attrs, name: &str, or| xml::get(attrs, name).map_or(or, |v| is_true(Some(v)));
    let form = |compact: bool, outline: bool| match (compact, outline) {
        (true, true) => PivotForm::Compact,
        (false, true) => PivotForm::Outline,
        (_, false) => PivotForm::Tabular,
    };
    let mut forms: Vec<PivotForm> = Vec::new();
    let found = (|| {
        let root = xml::root(r.text, r.part).ok()?;
        let top = xml::children(r.text, &root, r.part).ok()?;
        let fields = top.iter().find(|n| n.local == "pivotFields")?;
        let fields = xml::children(r.text, fields, r.part).ok()?;
        for a in &r.pivot.rows {
            if let PivotAxis::Field(f) = a {
                let attrs = xml::tag_attrs(fields.get(*f)?.tag(r.text), r.part).ok()?;
                forms.push(form(
                    on(&attrs, "compact", true),
                    on(&attrs, "outline", true),
                ));
            }
        }
        Some(())
    })();
    let own = form(on(attrs, "compact", true), on(attrs, "outline", false));
    r.pivot.form = forms.first().copied().unwrap_or(own);
    let inner = forms.len().saturating_sub(1);
    // The form of the innermost field makes no difference.
    if found.is_none() || forms.iter().take(inner).any(|f| *f != r.pivot.form) {
        r.lock("Its fields have different layouts.");
    }
}

fn axis_levels(pivot: &Pivot, rows: bool) -> Vec<PivotAxis> {
    let axis = if rows { &pivot.rows } else { &pivot.cols };
    let several = pivot.values.len() > 1;
    let kept = axis.iter().filter(|a| several || **a != PivotAxis::Values);
    kept.copied().collect()
}

/// What the rows or columns of the table are for.
fn read_lines(r: &Reading<'_>, node: Option<&Node>, rows: bool) -> Result<Vec<PivotLine>, Error> {
    let levels = axis_levels(&r.pivot, rows);
    let Some(node) = node else {
        return Ok(Vec::new());
    };
    if levels.is_empty() {
        let line = PivotLine::default();
        return Ok(match r.pivot.values.is_empty() {
            true => Vec::new(),
            false => vec![line],
        });
    }
    let mut out = Vec::new();
    let mut path: Vec<usize> = Vec::new();
    for line in r.children(node)? {
        let attrs = r.attrs(&line)?;
        let number = |attrs: &Attrs, name| {
            let v = xml::get(attrs, name).and_then(|v| v.parse::<usize>().ok());
            v.unwrap_or(0)
        };
        let kept = number(&attrs, "r").min(levels.len());
        path.resize(kept, NO_ITEM);
        for x in r.children(&line)?.iter().take(levels.len() - kept) {
            path.push(number(&r.attrs(x)?, "v"));
        }
        let level = path.len().saturating_sub(1);
        let kind = match xml::get(&attrs, "t") {
            None | Some("data") if level + 1 < levels.len() => LineKind::Group,
            None | Some("data") => LineKind::Item,
            Some("grand") => LineKind::GrandTotal,
            _ => LineKind::Subtotal,
        };
        let mut items = Vec::new();
        for (x, l) in path.iter().zip(&levels) {
            if let (PivotAxis::Field(f), false) = (l, *x == NO_ITEM || kind == LineKind::GrandTotal)
            {
                items.push(r.items[*f].get(*x).cloned().unwrap_or_default());
            }
        }
        out.push(PivotLine {
            kind,
            items,
            level: if kind == LineKind::GrandTotal {
                0
            } else {
                level as u32
            },
            value: number(&attrs, "i") as u32,
        });
    }
    Ok(out)
}

/// Fields whose items pivot tables point at.
pub(super) fn on_axes(pivot: &Pivot) -> impl Iterator<Item = usize> {
    let axes = pivot.rows.iter().chain(&pivot.cols);
    let fields = axes.filter_map(|a| match a {
        PivotAxis::Field(f) => Some(*f),
        PivotAxis::Values => None,
    });
    fields.chain(pivot.filters.iter().copied())
}

struct Writing<'a> {
    pivot: &'a Pivot,
    /// The fields whose values the records list, which then have items too.
    listed: &'a [bool],
    date1904: bool,
    p: &'a str,
    /// For every field on an axis, the place of each item in its list.
    places: HashMap<usize, HashMap<Key, usize>>,
}

/// The text of the part. `old` is the text so far, and the pivot table that
/// was read from it.
pub(super) fn write(
    old: Option<(&str, &Pivot)>,
    pivot: &Pivot,
    cache_id: u32,
    listed: &[bool],
    format_id: &mut dyn FnMut(&str) -> u32,
    date1904: bool,
    part: &str,
) -> Result<String, Error> {
    let text = old.map_or(NEW, |o| o.0);
    let root = xml::root(text, part)?;
    let p = root.prefix.as_str();
    let children = xml::children(text, &root, part)?;
    let mut edits = Vec::new();
    let mut put = |name: &str, new: String| {
        let mut new = Some(new);
        for n in children.iter().filter(|n| n.local == name) {
            edits.push((n.range(), new.take().unwrap_or_default()));
        }
        if let Some(new) = new {
            let at = xml::insert_at(&root, &children, ORDER, name);
            edits.push((at..at, new));
        }
    };
    let name = escape_free(&pivot.name);
    let id = cache_id.to_string();
    let compact = pivot.form == PivotForm::Compact;
    let outline = pivot.form != PivotForm::Tabular;
    let own = |c: &Option<String>| c.as_deref().map(escape_free);
    let captions = [&pivot.row_caption, &pivot.col_caption, &pivot.total_caption].map(own);
    let mut attrs = vec![
        ("name", Some(name.as_str())),
        ("cacheId", Some(id.as_str())),
    ];
    // The values are the last field of their axis if nothing is said.
    let place = |axis: &[PivotAxis]| {
        let at = axis.iter().position(|a| *a == PivotAxis::Values);
        at.filter(|i| i + 1 < axis.len())
    };
    let many = pivot.values.len() > 1;
    let on_rows = many && pivot.rows.contains(&PivotAxis::Values);
    let position = place(if on_rows { &pivot.rows } else { &pivot.cols });
    let position = position.filter(|_| many).map(|i| i.to_string());
    if pivot.locked.is_none() {
        attrs.extend([
            ("dataOnRows", on_rows.then_some("1")),
            ("dataPosition", position.as_deref()),
            ("rowGrandTotals", (!pivot.row_total).then_some("0")),
            ("colGrandTotals", (!pivot.col_total).then_some("0")),
            ("compact", (!compact).then_some("0")),
            ("compactData", (!compact).then_some("0")),
            ("outline", outline.then_some("1")),
            ("outlineData", outline.then_some("1")),
            ("rowHeaderCaption", captions[0].as_deref()),
            ("colHeaderCaption", captions[1].as_deref()),
            ("grandTotalCaption", captions[2].as_deref()),
        ]);
    }
    let tag = xml::set_attrs(root.tag(text), &attrs, part)?;
    put("location", location(pivot, p));
    if pivot.locked.is_none() {
        let mut w = Writing {
            pivot,
            listed,
            date1904,
            p,
            places: HashMap::new(),
        };
        let old_fields = children.iter().find(|n| n.local == "pivotFields");
        let old_fields = old_fields
            .map(|n| xml::children(text, n, part))
            .transpose()?;
        let mut fields = format!("<{p}pivotFields count=\"{}\">", pivot.fields.len());
        for (i, f) in pivot.fields.iter().enumerate() {
            let before = old.and_then(|(_, o)| o.fields.iter().position(|o| o.name == f.name));
            let before = before.and_then(|b| old_fields.as_ref()?.get(b));
            fields += &w.field(i, before.map(|n| (text, n)), format_id, part)?;
        }
        put("pivotFields", fields + &format!("</{p}pivotFields>"));
        for (rows, fields, items) in [
            (true, "rowFields", "rowItems"),
            (false, "colFields", "colItems"),
        ] {
            put(fields, w.axis(rows, fields));
            put(items, w.lines(rows, items));
        }
        put("pageFields", w.filters());
        put("dataFields", w.values(format_id));
        // What is formatted there is named by the places of items.
        let same = old.is_some_and(|(_, o)| {
            let axes = |p: &Pivot| (p.rows.clone(), p.cols.clone(), p.filters.clone());
            let items = |p: &Pivot| -> Vec<_> {
                on_axes(p)
                    .map(|f| (p.items(f, date1904), p.fields[f].sort))
                    .collect()
            };
            o.fields.len() == pivot.fields.len()
                && axes(o) == axes(pivot)
                && o.values == pivot.values
                && items(o) == items(pivot)
        });
        if !same {
            for name in ["formats", "conditionalFormats", "chartFormats"] {
                put(name, String::new());
            }
        }
    }
    let on = u8::from;
    let style = pivot.style.as_ref();
    let style = style.map_or(String::new(), |s| format!(" name=\"{}\"", escape_attr(s)));
    put(
        "pivotTableStyleInfo",
        format!(
            "<{p}pivotTableStyleInfo{style} showRowHeaders=\"{}\" showColHeaders=\"{}\" showRowStripes=\"{}\" showColStripes=\"{}\" showLastColumn=\"1\"/>",
            on(pivot.row_headers),
            on(pivot.col_headers),
            on(pivot.row_stripes),
            on(pivot.col_stripes)
        ),
    );
    edits.push((root.start..root.tag_end, tag));
    Ok(xml::splice(text, edits))
}

/// For [`xml::set_attrs`], which escapes itself.
fn escape_free(text: &str) -> String {
    xml::encode_xstring(text)
}

fn location(pivot: &Pivot, p: &str) -> String {
    let layout = &pivot.layout;
    let only_values = pivot.values.len() > 1
        && !pivot.rows.contains(&PivotAxis::Values)
        && !pivot.cols.iter().any(|a| *a != PivotAxis::Values);
    let filters = match pivot.filters.len() {
        0 => String::new(),
        n => format!(" rowPageCount=\"{n}\" colPageCount=\"1\""),
    };
    let area: CellRange = pivot.range;
    format!(
        "<{p}location ref=\"{}\" firstHeaderRow=\"{}\" firstDataRow=\"{}\" firstDataCol=\"{}\"{filters}/>",
        range_name(&area),
        u8::from(!only_values),
        layout.header_rows,
        layout.header_cols
    )
}

impl Writing<'_> {
    fn field(
        &mut self,
        i: usize,
        old: Option<(&str, &Node)>,
        format_id: &mut dyn FnMut(&str) -> u32,
        part: &str,
    ) -> Result<String, Error> {
        let (pivot, p) = (self.pivot, self.p);
        let f: &PivotField = &pivot.fields[i];
        let is = |list: &[PivotAxis]| list.contains(&PivotAxis::Field(i));
        let axis = match () {
            _ if is(&pivot.rows) => Some("axisRow"),
            _ if is(&pivot.cols) => Some("axisCol"),
            _ if pivot.filters.contains(&i) => Some("axisPage"),
            _ => None,
        };
        let caption = f.caption.as_deref().map(escape_free);
        let format = pivot
            .cache
            .columns
            .get(i)
            .map_or(0, |c| format_id(&c.format));
        let format = (format > 0).then(|| format.to_string());
        let data = pivot.values.iter().any(|v| v.field == i);
        let several = axis == Some("axisPage") && !f.hidden.is_empty();
        let bare = format!("<{p}pivotField showAll=\"0\"/>");
        let tag = xml::set_attrs(
            old.map_or(bare.as_str(), |(text, n)| n.tag(text)),
            &[
                ("name", caption.as_deref()),
                ("axis", axis),
                ("dataField", data.then_some("1")),
                ("numFmtId", format.as_deref()),
                ("compact", (pivot.form != PivotForm::Compact).then_some("0")),
                ("outline", (pivot.form == PivotForm::Tabular).then_some("0")),
                ("showAll", Some("0")),
                ("multipleItemSelectionAllowed", several.then_some("1")),
                ("sortType", sort_type(f)),
                ("defaultSubtotal", (!f.subtotal).then_some("0")),
            ],
            part,
        )?;
        let mut body = String::new();
        let listed = self.listed.get(i) == Some(&true);
        if axis.is_some() || listed || f.group != PivotGroup::None {
            body += &self.items(i);
        }
        if let (Some(v), Some(_)) = (f.sort.by_value, axis) {
            body += &format!(
                "<{p}autoSortScope><{p}pivotArea dataOnly=\"0\" outline=\"0\" fieldPosition=\"0\"><{p}references count=\"1\"><{p}reference field=\"4294967294\" count=\"1\" selected=\"0\"><{p}x v=\"{v}\"/></{p}reference></{p}references></{p}pivotArea></{p}autoSortScope>"
            );
        }
        if let Some((text, node)) = old {
            for n in xml::children(text, node, part)? {
                if n.local == "extLst" {
                    body += &text[n.range()];
                }
            }
        }
        let open = xml::open_tag(&tag);
        if body.is_empty() {
            return Ok(format!("{}/>", open.trim_end_matches('>')));
        }
        Ok(format!("{open}{body}</{p}pivotField>"))
    }

    /// The items of a field, by the places of their values in the cache.
    fn items(&mut self, i: usize) -> String {
        let (pivot, p) = (self.pivot, self.p);
        let f = &pivot.fields[i];
        let listed: Vec<CellValue> = match f.group {
            PivotGroup::None => {
                let column = pivot.cache.columns.get(i);
                column.map(|c| c.items.clone()).unwrap_or_default()
            }
            _ => pivot
                .groups(i, self.date1904)
                .into_iter()
                .map(|g| g.0)
                .collect(),
        };
        let index: HashMap<Key, usize> = listed.iter().map(Key::of).zip(0..).collect();
        let mut shown = match f.group {
            PivotGroup::None => pivot.items(i, self.date1904),
            _ => listed,
        };
        if f.sort.descending && f.sort.by_value.is_none() {
            shown.reverse();
        }
        let hidden: Vec<Key> = f.hidden.iter().map(Key::of).collect();
        let folded: Vec<Key> = f.collapsed.iter().map(Key::of).collect();
        let mut out = String::new();
        let mut places = HashMap::with_capacity(shown.len());
        for (place, v) in shown.iter().enumerate() {
            let key = Key::of(v);
            let h = if hidden.contains(&key) {
                " h=\"1\""
            } else {
                ""
            };
            let sd = if folded.contains(&key) {
                " sd=\"0\""
            } else {
                ""
            };
            let x = index.get(&key).copied().unwrap_or(0);
            out += &format!("<{p}item{h}{sd} x=\"{x}\"/>");
            places.insert(key, place);
        }
        let mut count = shown.len();
        if f.subtotal {
            out += &format!("<{p}item t=\"default\"/>");
            count += 1;
        }
        self.places.insert(i, places);
        format!("<{p}items count=\"{count}\">{out}</{p}items>")
    }

    fn axis(&self, rows: bool, name: &str) -> String {
        let p = self.p;
        let levels = axis_levels(self.pivot, rows);
        if levels.is_empty() {
            return String::new();
        }
        let mut out = format!("<{p}{name} count=\"{}\">", levels.len());
        for l in &levels {
            out += &match l {
                PivotAxis::Field(f) => format!("<{p}field x=\"{f}\"/>"),
                PivotAxis::Values => format!("<{p}field x=\"-2\"/>"),
            };
        }
        out + &format!("</{p}{name}>")
    }

    fn lines(&self, rows: bool, name: &str) -> String {
        let p = self.p;
        let levels = axis_levels(self.pivot, rows);
        let lines = match rows {
            true => &self.pivot.layout.rows,
            false => &self.pivot.layout.cols,
        };
        let count = lines.len().max(1);
        let mut out = format!("<{p}{name} count=\"{count}\">");
        if levels.is_empty() || lines.is_empty() {
            return out + &format!("<{p}i/></{p}{name}>");
        }
        let outline = rows && self.pivot.form != PivotForm::Tabular;
        let mut before: Vec<usize> = Vec::new();
        for line in lines {
            let value = line.value as usize;
            let mut path = Vec::with_capacity(levels.len());
            let mut items = line.items.iter();
            for l in levels.iter().take(line.level as usize + 1) {
                path.push(match l {
                    PivotAxis::Values => value,
                    PivotAxis::Field(f) => items.next().map_or(NO_ITEM, |v| {
                        let places = self.places.get(f);
                        places
                            .and_then(|p| p.get(&Key::of(v)))
                            .copied()
                            .unwrap_or(0)
                    }),
                });
            }
            let kind = match line.kind {
                LineKind::Item | LineKind::Group => "",
                LineKind::Subtotal => " t=\"default\"",
                LineKind::GrandTotal => {
                    path = vec![0];
                    " t=\"grand\""
                }
            };
            let last = path.len() - 1;
            let kept = match outline {
                true => last,
                false => path
                    .iter()
                    .zip(&before)
                    .take_while(|(a, b)| a == b)
                    .count()
                    .min(last),
            };
            let r = if kept > 0 {
                format!(" r=\"{kept}\"")
            } else {
                String::new()
            };
            let i = if value > 0 {
                format!(" i=\"{value}\"")
            } else {
                String::new()
            };
            out += &format!("<{p}i{kind}{r}{i}>");
            for x in &path[kept..] {
                out += &match x {
                    0 => format!("<{p}x/>"),
                    x => format!("<{p}x v=\"{x}\"/>"),
                };
            }
            out += &format!("</{p}i>");
            before = path;
        }
        out + &format!("</{p}{name}>")
    }

    fn filters(&self) -> String {
        let p = self.p;
        let list = &self.pivot.filters;
        if list.is_empty() {
            return String::new();
        }
        let mut out = format!("<{p}pageFields count=\"{}\">", list.len());
        for f in list {
            let chosen = self.pivot.fields[*f].chosen.as_ref();
            let place = chosen.and_then(|c| self.places.get(f)?.get(&Key::of(c)));
            let item = place.map_or(String::new(), |i| format!(" item=\"{i}\""));
            out += &format!("<{p}pageField fld=\"{f}\"{item} hier=\"-1\"/>");
        }
        out + &format!("</{p}pageFields>")
    }

    fn values(&self, format_id: &mut dyn FnMut(&str) -> u32) -> String {
        let p = self.p;
        let list = &self.pivot.values;
        if list.is_empty() {
            return String::new();
        }
        let mut out = format!("<{p}dataFields count=\"{}\">", list.len());
        for v in list {
            let word = |list: &[(Summary, &'static str)]| {
                let found = list.iter().find(|s| s.0 == v.summary);
                found.map_or("sum", |s| s.1)
            };
            let mut more = String::new();
            if v.summary != Summary::Sum {
                more += &format!(" subtotal=\"{}\"", word(&SUMMARIES));
            }
            let shown = SHOWN_AS.iter().find(|s| s.0 == v.show);
            if let Some((_, name)) = shown.filter(|s| s.0 != ShowAs::Value) {
                more += &format!(" showDataAs=\"{name}\"");
            }
            more += " baseField=\"0\" baseItem=\"0\"";
            let format = match &v.number_format {
                Some(f) => format_id(f),
                None if v.show != ShowAs::Value => 10,
                None => 0,
            };
            if format > 0 {
                more += &format!(" numFmtId=\"{format}\"");
            }
            let name = escape_attr(&xml::encode_xstring(&v.name));
            out += &format!("<{p}dataField name=\"{name}\" fld=\"{}\"{more}/>", v.field);
        }
        out + &format!("</{p}dataFields>")
    }
}

/// Without a sort type the order is that of the list of items, which the
/// user can change.
fn sort_type(f: &PivotField) -> Option<&'static str> {
    match (f.sort.descending, f.sort.by_value) {
        (true, _) => Some("descending"),
        (false, Some(_)) => Some("ascending"),
        (false, None) => None,
    }
}
