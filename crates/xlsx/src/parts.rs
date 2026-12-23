//! Merged cells, frozen panes, the filter and hidden or sized rows of a
//! worksheet: what stands around its cells.

use std::ops::Range;

use ed_model::sheet::{
    CellRange, CellRef, Compare, Condition, Criteria, DateGroup, Filter, Frozen, Lines, Outline,
    PageSetup, Runs, Scenarios, Screen, Sheet, SheetProtection, SheetTab, SparkGroup, Spot,
    usable_merges,
};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROW_HEIGHT, MAX_ROWS};

use crate::Error;
use crate::cell_links::{self, RawLink};
use crate::formulas::SheetFormulas;
use crate::links::Links;
use crate::page_setup;
use crate::protect;
use crate::refs;
use crate::rules::{self, Rules};
use crate::sheet::{Context, Layout};
use crate::sparks;
use crate::spots;
use crate::styles::StyleWriter;
use crate::tab;
use crate::xml::{self, Node, escape_attr};

/// The order the schema gives a worksheet's children.
const ORDER: &[&str] = &[
    "sheetPr",
    "dimension",
    "sheetViews",
    "sheetFormatPr",
    "cols",
    "sheetData",
    "sheetCalcPr",
    "sheetProtection",
    "protectedRanges",
    "scenarios",
    "autoFilter",
    "sortState",
    "dataConsolidate",
    "customSheetViews",
    "mergeCells",
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

/// A tail of hidden or sized rows at least this long is written as the
/// sheet's default, as Excel does, instead of row by row.
const LONG_TAIL: u32 = 1000;

/// What the file says about the parts of a sheet.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    pub merges: Vec<CellRange>,
    pub heights: Runs<f64>,
    pub hidden_rows: Lines,
    pub hidden_cols: Lines,
    pub outline: Outline,
    pub frozen: Frozen,
    pub filter: Option<Box<Filter>>,
    pub page: PageSetup,
    pub screen: Screen,
    pub spot: Spot,
    /// Its state is in the workbook part.
    pub tab: SheetTab,
    pub rules: Rules,
    pub sparks: Vec<SparkGroup>,
    pub protection: SheetProtection,
    pub scenarios: Scenarios,
    pub links: Vec<RawLink>,
}

/// What rows are like that the file does not list.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowDefault {
    pub height: Option<f64>,
    pub hidden: bool,
}

/// The height and visibility a listed row has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowShape {
    pub height: Option<f64>,
    pub hidden: bool,
    /// In how many groups it is.
    pub level: u8,
    /// Beside a folded group.
    pub folded: bool,
}

pub(crate) fn is_true(v: Option<&str>) -> bool {
    matches!(v, Some("1" | "true"))
}

pub(crate) fn row_default(attrs: &[(String, String)]) -> RowDefault {
    let custom = is_true(xml::get(attrs, "customHeight"));
    let height = xml::get(attrs, "defaultRowHeight").and_then(height);
    RowDefault {
        height: height.filter(|_| custom),
        hidden: is_true(xml::get(attrs, "zeroHeight")),
    }
}

pub(crate) fn height(v: &str) -> Option<f64> {
    let h: f64 = v.trim().parse().ok()?;
    h.is_finite().then(|| h.clamp(0.0, MAX_ROW_HEIGHT))
}

/// Builds the runs of heights and hidden rows from the rows listed.
pub(crate) fn rows(mut listed: Vec<(u32, RowShape)>, default: RowDefault) -> (Runs<f64>, Lines) {
    let (mut heights, mut hidden) = (Runs::default(), Lines::default());
    let mut fill = |first: u32, last: u32, height: Option<f64>, hide: bool| {
        if first > last {
            return;
        }
        if let Some(h) = height {
            heights.push(first, last, h);
        }
        if hide {
            hidden.push(first, last, ());
        }
    };
    listed.sort_by_key(|r| r.0);
    let mut next = 0;
    for (row, shape) in listed {
        if row < next {
            continue;
        }
        if row > next {
            fill(next, row - 1, default.height, default.hidden);
        }
        fill(row, row, shape.height, shape.hidden);
        next = row + 1;
    }
    if next < MAX_ROWS {
        fill(next, MAX_ROWS - 1, default.height, default.hidden);
    }
    // With every row hidden there would be nothing to show.
    if hidden.next_free(0) >= MAX_ROWS {
        hidden.set(0, 0, None);
    }
    (heights, hidden)
}

pub(crate) fn range(v: &str) -> Option<CellRange> {
    let v = v.trim();
    let (a, b) = v.split_once(':').unwrap_or((v, v));
    let (a, b) = (refs::parse_cell(a)?, refs::parse_cell(b)?);
    let r = CellRange {
        top: a.row.min(b.row),
        left: a.col.min(b.col),
        bottom: a.row.max(b.row),
        right: a.col.max(b.col),
    };
    r.is_valid().then_some(r)
}

pub(crate) fn range_name(r: &CellRange) -> String {
    let cell = |row, col| refs::cell_name(CellRef { row, col });
    let (a, b) = (cell(r.top, r.left), cell(r.bottom, r.right));
    if a == b { a } else { format!("{a}:{b}") }
}

fn top<'a>(layout: &'a Layout, name: &str) -> Option<&'a Node> {
    layout.top.iter().find(|n| n.local == name)
}

/// Reads the elements around the cells into `layout.parts`.
pub(crate) fn read(text: &str, layout: &mut Layout, ctx: &Context<'_>) -> Result<(), Error> {
    let part = ctx.part;
    let reader = rules::Reader {
        text,
        part,
        looks: ctx.looks,
        palette: ctx.palette,
    };
    layout.parts.rules = reader.read(layout)?;
    (layout.parts.page, layout.parts.screen) = page_setup::read(text, &layout.top, part)?;
    layout.parts.spot = spots::read(text, &layout.top, part)?;
    layout.parts.tab.color = tab::color(text, &layout.top, ctx.palette, part)?;
    crate::outline::sides(text, &layout.top, &mut layout.parts.outline, part)?;
    layout.parts.protection = protect::read(text, &layout.top, part)?;
    layout.parts.links = cell_links::read(text, &layout.top, part)?;
    layout.parts.scenarios = crate::scenarios::read(text, &layout.top, part)?;
    layout.parts.sparks = sparks::read(text, top(layout, "extLst"), ctx.palette, part)?;
    if let Some(node) = top(layout, "mergeCells") {
        let mut list = Vec::new();
        for m in xml::children(text, node, part)? {
            let attrs = xml::tag_attrs(m.tag(text), part)?;
            list.extend(xml::get(&attrs, "ref").and_then(range));
        }
        layout.parts.merges = usable_merges(list);
    }
    if let Some(node) = top(layout, "sheetViews") {
        (layout.parts.frozen, layout.parts.screen.split) = read_panes(text, node, part)?;
    }
    if let Some(node) = top(layout, "autoFilter") {
        layout.parts.filter = read_filter(text, node, part)?.map(Box::new);
    }
    Ok(())
}

fn first_view(text: &str, views: &Node, part: &str) -> Result<Option<Node>, Error> {
    let views = xml::children(text, views, part)?;
    Ok(views.into_iter().find(|n| n.local == "sheetView"))
}

/// What the places of the bars are counted from, next to the cells: the
/// usual size of the headings, in twips.
const HEADINGS: (u32, u32) = (408, 288);

fn read_panes(
    text: &str,
    views: &Node,
    part: &str,
) -> Result<(Frozen, Option<ed_model::sheet::Split>), Error> {
    let none = (Frozen::default(), None);
    let Some(view) = first_view(text, views, part)? else {
        return Ok(none);
    };
    let children = xml::children(text, &view, part)?;
    let Some(pane) = children.iter().find(|n| n.local == "pane") else {
        return Ok(none);
    };
    let attrs = xml::tag_attrs(pane.tag(text), part)?;
    let lines = |name| {
        let n = xml::get(&attrs, name).and_then(|v| v.trim().parse::<f64>().ok());
        n.map_or(0, |n: f64| n as u32)
    };
    // Rows scrolled off above the frozen ones are taken in with them.
    let view_attrs = xml::tag_attrs(view.tag(text), part)?;
    let corner = xml::get(&view_attrs, "topLeftCell").and_then(refs::parse_cell);
    let corner = corner.unwrap_or_default();
    if !matches!(xml::get(&attrs, "state"), Some("frozen" | "frozenSplit")) {
        // Bars next to the headings divide nothing.
        let place = |name, head: u32| lines(name).saturating_sub(head).min(200_000);
        let rest = xml::get(&attrs, "topLeftCell").and_then(refs::parse_cell);
        let split = ed_model::sheet::Split {
            x: place("xSplit", HEADINGS.0),
            y: place("ySplit", HEADINGS.1),
            first: corner,
            rest: rest.unwrap_or(corner),
        };
        return Ok((Frozen::default(), Some(split).filter(|s| s.x + s.y > 0)));
    }
    let count = |n: u32, off: u32, limit: u32| match n {
        0 => 0,
        n => n.saturating_add(off).min(limit - 1),
    };
    let frozen = Frozen {
        rows: count(lines("ySplit"), corner.row, MAX_ROWS),
        cols: count(lines("xSplit"), corner.col, MAX_COLS),
    };
    Ok((frozen, None))
}

pub(crate) fn read_filter(text: &str, node: &Node, part: &str) -> Result<Option<Filter>, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let Some(range) = xml::get(&attrs, "ref").and_then(range) else {
        return Ok(None);
    };
    let mut filter = Filter {
        range,
        columns: Default::default(),
    };
    for column in xml::children(text, node, part)? {
        if column.local != "filterColumn" {
            continue;
        }
        let attrs = xml::tag_attrs(column.tag(text), part)?;
        let id = xml::get(&attrs, "colId").and_then(|v| v.trim().parse::<u32>().ok());
        let Some(id) = id.filter(|id| *id <= range.right - range.left) else {
            continue;
        };
        let children = xml::children(text, &column, part)?;
        let known = match children.as_slice() {
            [] => continue,
            [one] => read_criteria(text, one, part)?,
            _ => None,
        };
        let raw = || Criteria::Other(text[column.inner()].to_owned());
        filter.columns.insert(id, known.unwrap_or_else(raw));
    }
    Ok(Some(filter))
}

/// `None` for a kind of condition the model does not have.
fn read_criteria(text: &str, node: &Node, part: &str) -> Result<Option<Criteria>, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let children = xml::children(text, node, part)?;
    let mut list = Vec::new();
    for c in &children {
        list.push((c.local.as_str(), xml::tag_attrs(c.tag(text), part)?));
    }
    let val = |a: &[(String, String)]| xml::get(a, "val").unwrap_or("").to_owned();
    Ok(match node.local.as_str() {
        "filters" => {
            let (mut shown, mut dates) = (Vec::new(), Vec::new());
            for (name, a) in &list {
                match *name {
                    "filter" => shown.push(val(a)),
                    "dateGroupItem" => match read_date_group(a) {
                        Some(d) => dates.push(d),
                        None => return Ok(None),
                    },
                    _ => return Ok(None),
                }
            }
            Some(Criteria::Values {
                shown,
                blanks: is_true(xml::get(&attrs, "blank")),
                dates,
            })
        }
        "top10" => {
            let count = xml::get(&attrs, "val").and_then(|v| v.trim().parse::<f64>().ok());
            count.filter(|c| c.is_finite()).map(|count| Criteria::Top {
                count,
                percent: is_true(xml::get(&attrs, "percent")),
                bottom: xml::get(&attrs, "top").is_some_and(|v| !is_true(Some(v))),
            })
        }
        "dynamicFilter" => xml::get(&attrs, "type").map(|t| Criteria::Dynamic(t.to_owned())),
        "customFilters" if (1..=2).contains(&list.len()) => {
            let mut conditions = list.iter().map(|(_, a)| Condition {
                op: match xml::get(a, "operator") {
                    Some("notEqual") => Compare::NotEqual,
                    Some("lessThan") => Compare::Less,
                    Some("lessThanOrEqual") => Compare::LessOrEqual,
                    Some("greaterThan") => Compare::Greater,
                    Some("greaterThanOrEqual") => Compare::GreaterOrEqual,
                    _ => Compare::Equal,
                },
                value: val(a),
            });
            conditions.next().map(|first| Criteria::Custom {
                first,
                second: conditions.next(),
                both: is_true(xml::get(&attrs, "and")),
            })
        }
        _ => None,
    })
}

/// `None` for a group down to the hour or finer.
fn read_date_group(attrs: &[(String, String)]) -> Option<DateGroup> {
    let number = |name| xml::get(attrs, name).and_then(|v| v.trim().parse::<i32>().ok());
    let part = |name| u8::try_from(number(name)?).ok();
    let year = number("year")?;
    let (month, day) = match xml::get(attrs, "dateTimeGrouping")? {
        "year" => (None, None),
        "month" => (Some(part("month")?), None),
        "day" => (Some(part("month")?), Some(part("day")?)),
        _ => return None,
    };
    Some(DateGroup { year, month, day })
}

pub(crate) fn filter_xml(p: &str, filter: &Filter) -> String {
    let mut out = format!("<{p}autoFilter ref=\"{}\">", range_name(&filter.range));
    for (id, criteria) in &filter.columns {
        out += &format!("<{p}filterColumn colId=\"{id}\">");
        match criteria {
            Criteria::Values {
                shown,
                blanks,
                dates,
            } => {
                out += &format!("<{p}filters{}>", if *blanks { " blank=\"1\"" } else { "" });
                for v in shown {
                    out += &format!("<{p}filter val=\"{}\"/>", escape_attr(v));
                }
                for d in dates {
                    out += &format!("<{p}dateGroupItem year=\"{}\"", d.year);
                    let mut unit = "year";
                    if let Some(month) = d.month {
                        out += &format!(" month=\"{month}\"");
                        unit = "month";
                        if let Some(day) = d.day {
                            out += &format!(" day=\"{day}\"");
                            unit = "day";
                        }
                    }
                    out += &format!(" dateTimeGrouping=\"{unit}\"/>");
                }
                out += &format!("</{p}filters>");
            }
            Criteria::Top {
                count,
                percent,
                bottom,
            } => {
                let top = if *bottom { " top=\"0\"" } else { "" };
                let percent = if *percent { " percent=\"1\"" } else { "" };
                out += &format!("<{p}top10{top}{percent} val=\"{count}\"/>");
            }
            Criteria::Dynamic(name) => {
                out += &format!("<{p}dynamicFilter type=\"{}\"/>", escape_attr(name));
            }
            Criteria::Custom {
                first,
                second,
                both,
            } => {
                let and = if *both && second.is_some() {
                    " and=\"1\""
                } else {
                    ""
                };
                out += &format!("<{p}customFilters{and}>");
                for c in std::iter::once(first).chain(second) {
                    let op = match c.op {
                        Compare::Equal => "",
                        Compare::NotEqual => " operator=\"notEqual\"",
                        Compare::Less => " operator=\"lessThan\"",
                        Compare::LessOrEqual => " operator=\"lessThanOrEqual\"",
                        Compare::Greater => " operator=\"greaterThan\"",
                        Compare::GreaterOrEqual => " operator=\"greaterThanOrEqual\"",
                    };
                    // Excel writes "not blank" as not equal to a space.
                    let value = if c.value.is_empty() { " " } else { &c.value };
                    out += &format!("<{p}customFilter{op} val=\"{}\"/>", escape_attr(value));
                }
                out += &format!("</{p}customFilters>");
            }
            Criteria::Other(raw) => out += raw,
        }
        out += &format!("</{p}filterColumn>");
    }
    out + &format!("</{p}autoFilter>")
}

/// Edits that bring merges, panes and the filter to what `model` says.
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch(
    text: &str,
    layout: &Layout,
    model: &Sheet,
    part: &str,
    links: &Links,
    formulas: SheetFormulas<'_>,
    styles: &mut StyleWriter<'_>,
    edits: &mut Vec<(Range<usize>, String)>,
) -> Result<(), Error> {
    let p = layout.prefix.as_str();
    let mut list: Vec<(usize, Range<usize>, String)> = Vec::new();
    // Takes the place of all elements of this name.
    let mut put = |name: &str, mut new: String| {
        let rank = ORDER.iter().position(|o| *o == name);
        let rank = rank.unwrap_or(ORDER.len());
        for node in layout.top.iter().filter(|n| n.local == name) {
            list.push((rank, node.range(), std::mem::take(&mut new)));
        }
        if !new.is_empty() {
            let at = xml::insert_at(&layout.root, &layout.top, ORDER, name);
            list.push((rank, at..at, new));
        }
    };
    let mut writer = rules::Writer {
        text,
        part,
        layout,
        old: &layout.parts.rules,
        model,
        formulas,
        styles,
        sparks: (layout.parts.sparks != model.sparks).then(|| sparks::groups_xml(&model.sparks)),
    };
    writer.write(&mut put)?;
    let (was, now) = (&layout.parts.protection, &model.protection);
    protect::write(text, &layout.top, p, was, now, part, &mut put)?;
    for (name, element) in &links.elements {
        let new = match element.as_str() {
            "" => String::new(),
            e if e.starts_with('<') => e.to_owned(),
            e => format!("<{p}{e}/>"),
        };
        put(name, new);
    }
    let new_panes =
        layout.parts.frozen != model.frozen || layout.parts.screen.split != model.screen.split;
    let selected = !model.tab.is_shown()
        && top(layout, "sheetViews").is_some_and(|n| text[n.range()].contains(" tabSelected="));
    let moved = new_panes || !spots::same(&layout.parts.spot, &model.spot);
    if moved || selected || !page_setup::same_view(&layout.parts.screen, &model.screen) {
        let views = match top(layout, "sheetViews").filter(|_| !new_panes) {
            Some(node) => text[node.range()].to_owned(),
            None => views_xml(text, layout, model, part)?,
        };
        let frozen = model.frozen != Frozen::default();
        let mut views = page_setup::views(&views, &model.screen, frozen, part)?;
        if moved {
            views = spots::write(&views, model, part)?;
        }
        put("sheetViews", tab::unselected(views, &model.tab));
    }
    page_setup::patch(text, layout, model, part, &mut put)?;
    if layout.parts.filter != model.filter {
        let new = model.filter.as_ref();
        put(
            "autoFilter",
            new.map_or(String::new(), |f| filter_xml(p, f)),
        );
    }
    if layout.parts.merges != model.merges {
        let mut new = String::new();
        if !model.merges.is_empty() {
            new = format!("<{p}mergeCells count=\"{}\">", model.merges.len());
            for m in &model.merges {
                new += &format!("<{p}mergeCell ref=\"{}\"/>", range_name(m));
            }
            new += &format!("</{p}mergeCells>");
        }
        put("mergeCells", new);
    }
    // Several may go in at the same place.
    list.sort_by_key(|(rank, ..)| *rank);
    edits.extend(list.into_iter().map(|(_, at, new)| (at, new)));
    Ok(())
}

/// The last of the parts that `rows` and `cols` divide the window into.
pub(crate) fn active_pane(rows: bool, cols: bool) -> &'static str {
    match (rows, cols) {
        (false, _) => "topRight",
        (_, false) => "bottomLeft",
        _ => "bottomRight",
    }
}

/// The `<sheetViews>` element with other panes.
fn views_xml(text: &str, layout: &Layout, model: &Sheet, part: &str) -> Result<String, Error> {
    let p = layout.prefix.as_str();
    let Frozen { rows, cols } = model.frozen;
    let mut pane = String::new();
    let split = model
        .screen
        .split
        .filter(|s| rows + cols == 0 && s.x + s.y > 0);
    let shown = split.map(|s| refs::cell_name(s.first));
    if let Some(s) = split {
        pane = format!("<{p}pane");
        for (name, n, head) in [("xSplit", s.x, HEADINGS.0), ("ySplit", s.y, HEADINGS.1)] {
            if n > 0 {
                pane += &format!(" {name}=\"{}\"", n + head);
            }
        }
        // Along a bar both parts show the same.
        let corner = refs::cell_name(CellRef {
            row: if s.y > 0 { s.rest.row } else { s.first.row },
            col: if s.x > 0 { s.rest.col } else { s.first.col },
        });
        let active = active_pane(s.y > 0, s.x > 0);
        pane += &format!(
            " topLeftCell=\"{corner}\" activePane=\"{active}\"/><{p}selection pane=\"{active}\"/>"
        );
    }
    if rows + cols > 0 {
        pane = format!("<{p}pane");
        for (name, n) in [("xSplit", cols), ("ySplit", rows)] {
            if n > 0 {
                pane += &format!(" {name}=\"{n}\"");
            }
        }
        let corner = CellRef {
            row: model.hidden_rows.next_free(rows).min(MAX_ROWS - 1),
            col: model.hidden_cols.next_free(cols).min(MAX_COLS - 1),
        };
        let active = active_pane(rows > 0, cols > 0);
        let corner = refs::cell_name(corner);
        pane += &format!(
            " topLeftCell=\"{corner}\" activePane=\"{active}\" state=\"frozen\"/><{p}selection pane=\"{active}\"/>"
        );
    }
    let at = shown
        .as_ref()
        .map_or(String::new(), |c| format!(" topLeftCell=\"{c}\""));
    let new_view = format!("<{p}sheetView{at} workbookViewId=\"0\">{pane}</{p}sheetView>");
    let Some(views) = top(layout, "sheetViews") else {
        return Ok(format!("<{p}sheetViews>{new_view}</{p}sheetViews>"));
    };
    let Some(view) = first_view(text, views, part)? else {
        return Ok(format!("<{p}sheetViews>{new_view}</{p}sheetViews>"));
    };
    // The selections belong to panes that may be gone. Without them Excel
    // selects A1.
    let mut inner = pane;
    for c in xml::children(text, &view, part)? {
        if !matches!(c.local.as_str(), "pane" | "selection") {
            inner += &text[c.range()];
        }
    }
    let tag = xml::set_attrs(view.tag(text), &[("topLeftCell", shown.as_deref())], part)?;
    let tag = tag.trim_end_matches("/>").trim_end_matches('>');
    let name = &view.prefix;
    Ok(format!(
        "{}{tag}>{inner}</{name}sheetView>{}",
        &text[views.start..view.start],
        &text[view.end..views.end]
    ))
}

/// How rows are to be written: the sheet's default and the rows that must
/// be listed because they differ from it.
pub(crate) struct RowPlan {
    pub default: RowDefault,
    /// Every row before this one is listed.
    pub list_until: u32,
}

impl RowPlan {
    pub fn new(model: &Sheet) -> RowPlan {
        fn tail<T: Copy>(runs: &[ed_model::sheet::Run<T>]) -> Option<ed_model::sheet::Run<T>> {
            let last = *runs.last()?;
            (last.last == MAX_ROWS - 1 && last.last - last.first >= LONG_TAIL).then_some(last)
        }
        let height = tail(model.row_heights.runs());
        let hidden = tail(model.hidden_rows.runs());
        let first = |r: Option<u32>| r.unwrap_or(0);
        RowPlan {
            default: RowDefault {
                height: height.map(|r| r.value),
                hidden: hidden.is_some(),
            },
            list_until: first(height.map(|r| r.first)).max(first(hidden.map(|r| r.first))),
        }
    }

    /// Rows with a height of their own or hidden, but for the long tails.
    pub fn special(&self, model: &Sheet) -> Vec<u32> {
        let heights = model.row_heights.runs().iter().map(|r| (r.first, r.last));
        let hidden = model.hidden_rows.runs().iter().map(|r| (r.first, r.last));
        let runs = heights
            .chain(hidden)
            .filter(|(a, b)| *b != MAX_ROWS - 1 || b - a < LONG_TAIL);
        (0..self.list_until)
            .chain(runs.flat_map(|(a, b)| a..=b))
            .chain(crate::outline::special(model))
            .collect()
    }

    /// The `<sheetFormatPr>` tag for this default.
    pub fn format_pr(
        &self,
        text: &str,
        layout: &Layout,
        depth: (u8, u8),
        part: &str,
    ) -> Result<String, Error> {
        let p = &layout.prefix;
        let bare = format!("<{p}sheetFormatPr defaultRowHeight=\"15\"/>");
        let node = top(layout, "sheetFormatPr");
        let tag = node.map_or(bare.as_str(), |n| n.tag(text));
        let height = self.default.height.map(xml::number);
        let was_custom = layout.row_default.height.is_some();
        let hidden = self.default.hidden.then_some("1");
        let mut changes = vec![("zeroHeight", hidden)];
        if height.is_some() || was_custom {
            changes.push(("defaultRowHeight", Some(height.as_deref().unwrap_or("15"))));
            changes.push(("customHeight", height.as_ref().map(|_| "1")));
        }
        let depth = [depth.0, depth.1].map(|d| (d > 0).then(|| d.to_string()));
        changes.push(("outlineLevelRow", depth[0].as_deref()));
        changes.push(("outlineLevelCol", depth[1].as_deref()));
        xml::set_attrs(tag, &changes, part)
    }

    pub fn put_format_pr(
        &self,
        text: &str,
        layout: &Layout,
        depth: (u8, u8),
        part: &str,
        edits: &mut Vec<(Range<usize>, String)>,
    ) -> Result<(), Error> {
        let new = self.format_pr(text, layout, depth, part)?;
        let at = match top(layout, "sheetFormatPr") {
            Some(n) => n.start..n.tag_end,
            None => {
                let at = xml::insert_at(&layout.root, &layout.top, ORDER, "sheetFormatPr");
                at..at
            }
        };
        edits.push((at, new));
        Ok(())
    }
}
