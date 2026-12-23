//! Worksheets: a streaming reader that never builds a tree of the sheet, and
//! a writer that patches `<sheetData>`, `<cols>` and `<dimension>` while
//! copying everything else, and every unchanged row and cell, verbatim.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use ed_model::sheet::{Cell, CellRange, CellRef, CellValue, Look, Sheet, StyleId};
use ed_model::sheet_ops::MAX_COLS;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::Error;
use crate::arrays::{self, Dynamic};
use crate::cell_links::RawLink;
use crate::formulas::{self, SheetFormulas};
use crate::links::Links;
use crate::parts::{self, Parts, RowDefault, RowPlan, RowShape};
use crate::refs;
use crate::strings::{SharedStrings, StringWriter};
use crate::styles::{Palette, StyleWriter};
use crate::tables_data;
use crate::xml::{self, Node, xml_error};

pub(crate) const TEMPLATE: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    "<dimension ref=\"A1\"/><sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>",
    "<sheetFormatPr defaultRowHeight=\"15\"/><sheetData/>",
    "<pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/>",
    "</worksheet>"
);

/// What the reader needs from the rest of the workbook.
/// The width Excel writes for a column of the default width, padding
/// included, when the sheet does not say otherwise.
const DEFAULT_WIDTH: f64 = 9.140625;

pub(crate) struct Context<'a> {
    pub strings: &'a SharedStrings,
    pub xf_count: usize,
    pub date1904: bool,
    pub part: &'a str,
    pub looks: &'a [Look],
    pub palette: &'a Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Number,
    Shared,
    Str,
    Inline,
    Bool,
    Error,
    Date,
}

impl Kind {
    fn attr(self) -> Option<&'static str> {
        match self {
            Kind::Number => None,
            Kind::Shared => Some("s"),
            Kind::Str => Some("str"),
            Kind::Inline => Some("inlineStr"),
            Kind::Bool => Some("b"),
            Kind::Error => Some("e"),
            Kind::Date => Some("d"),
        }
    }
}

/// A cell as read, with where it sits in the part.
#[derive(Clone, Debug)]
pub(crate) struct CellInfo {
    pub at: CellRef,
    pub cell: Cell,
    /// `s` as written, before any repair.
    pub xf: u32,
    pub kind: Kind,
    pub span: Range<usize>,
    pub tag: Range<usize>,
    pub formula: Option<Range<usize>>,
    pub value: Option<Range<usize>>,
    /// The shared-formula group and whether this cell is its master.
    pub shared: Option<(u32, bool)>,
}

#[derive(Clone, Debug)]
pub(crate) struct RowInfo {
    pub r: u32,
    /// The row's own format, when it has one.
    pub style: Option<u32>,
    pub shape: RowShape,
    pub tag: Range<usize>,
    pub span: Range<usize>,
}

#[derive(Clone, Debug)]
struct ColInfo {
    min: u32,
    max: u32,
    attrs: Vec<(String, String)>,
}

/// Where the parts of the sheet are, and its column widths.
#[derive(Debug, Default)]
pub(crate) struct Layout {
    pub sheet_data: Option<(Range<usize>, Range<usize>, bool)>,
    pub cols: Option<Range<usize>>,
    pub dimension: Option<Range<usize>>,
    pub widths: BTreeMap<u32, f64>,
    /// Formats of whole columns, but for the default one.
    pub col_styles: BTreeMap<u32, StyleId>,
    default_width: Option<f64>,
    cols_info: Vec<ColInfo>,
    pub prefix: String,
    /// The document element and its children.
    pub root: Node,
    pub top: Vec<Node>,
    pub row_default: RowDefault,
    pub parts: Parts,
}

/// What is being collected while inside a cell.
#[derive(PartialEq)]
enum Collect {
    None,
    Value,
    Formula,
    Inline,
}

/// The attributes of an `<f>`.
struct FormulaAttrs {
    kind: Option<String>,
    group: Option<u32>,
    range: Option<CellRange>,
    /// What stands in its place for a data table.
    data_table: Option<String>,
}

struct Pending {
    at: CellRef,
    xf: u32,
    kind: Kind,
    start: usize,
    tag: Range<usize>,
    value_text: Option<String>,
    inline_text: Option<String>,
    formula_text: Option<String>,
    formula_attrs: Option<FormulaAttrs>,
    formula: Option<Range<usize>>,
    value: Option<Range<usize>>,
    collect_start: usize,
}

/// Reads a worksheet in one pass, handing each row and cell to the
/// callbacks as it goes.
pub(crate) fn scan(
    text: &str,
    ctx: &Context<'_>,
    mut on_row: impl FnMut(RowInfo),
    mut on_cell: impl FnMut(CellInfo) -> Result<(), Error>,
) -> Result<Layout, Error> {
    let part = ctx.part;
    let mut layout = Layout::default();
    let offset = ed_opc::uncounted_mark(text);
    let mut reader = Reader::from_str(text);
    let mut in_data = false;
    let mut in_cols = false;
    let mut row: Option<RowInfo> = None;
    let mut listed: Vec<(u32, RowShape)> = Vec::new();
    let mut depth = 0usize;
    let mut last_row: Option<u32> = None;
    let mut next_col = 0u32;
    let mut cell: Option<Pending> = None;
    let mut collect = Collect::None;
    let mut buffer = String::new();
    let mut phonetic = 0usize;
    let mut in_inline_t = false;
    let mut masters: HashMap<u32, (CellRef, String)> = HashMap::new();

    loop {
        let before = offset + reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| xml_error(part, e))?;
        let after = offset + reader.buffer_position() as usize;
        match &event {
            Event::Start(e) | Event::Empty(e) if depth < 2 => {
                let empty = matches!(event, Event::Empty(_));
                let node = Node::new(e, before, after, empty);
                match depth {
                    0 => layout.root = node,
                    _ => layout.top.push(node),
                }
                depth += usize::from(!empty);
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                let node = match depth {
                    0 => Some(&mut layout.root),
                    1 => layout.top.last_mut(),
                    _ => None,
                };
                if let Some(n) = node {
                    (n.inner_end, n.end) = (before, after);
                }
            }
            _ => {}
        }
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(event, Event::Empty(_));
                let local = e.local_name();
                let local: &str = local.as_ref();
                if cell.is_some() {
                    match local {
                        "v" if !empty => {
                            collect = Collect::Value;
                            buffer.clear();
                            set_start(&mut cell, before);
                        }
                        "v" => {
                            if let Some(c) = cell.as_mut() {
                                c.value_text = Some(String::new());
                                c.value = Some(before..after);
                            }
                        }
                        "f" => {
                            let attrs = formula_attrs(e, part)?;
                            if let Some(c) = cell.as_mut() {
                                c.formula_attrs = Some(attrs);
                                if empty {
                                    c.formula = Some(before..after);
                                    c.formula_text = Some(String::new());
                                } else {
                                    c.collect_start = before;
                                }
                            }
                            if !empty {
                                collect = Collect::Formula;
                                buffer.clear();
                            }
                        }
                        "is" if !empty => {
                            collect = Collect::Inline;
                            buffer.clear();
                            set_start(&mut cell, before);
                        }
                        "is" => {
                            if let Some(c) = cell.as_mut() {
                                c.inline_text = Some(String::new());
                                c.value = Some(before..after);
                            }
                        }
                        "rPh" if !empty => phonetic += 1,
                        "t" if collect == Collect::Inline && phonetic == 0 && !empty => {
                            in_inline_t = true
                        }
                        _ => {}
                    }
                    continue;
                }
                match local {
                    "sheetData" => {
                        layout.prefix = prefix_of(e);
                        if empty {
                            layout.sheet_data = Some((before..after, before..after, true));
                        } else {
                            in_data = true;
                            layout.sheet_data = Some((before..after, after..after, false));
                        }
                    }
                    "dimension" if !in_data => layout.dimension = Some(before..after),
                    "sheetFormatPr" if !in_data => {
                        let attrs = xml::attrs(e, part)?;
                        layout.default_width = xml::get(&attrs, "defaultColWidth")
                            .and_then(|v| v.trim().parse().ok())
                            .filter(|w: &f64| w.is_finite() && *w > 0.0);
                        layout.row_default = parts::row_default(&attrs);
                    }
                    "cols" if !in_data => {
                        if empty {
                            layout.cols = Some(before..after);
                        } else {
                            in_cols = true;
                            layout.cols = Some(before..before);
                        }
                    }
                    "col" if in_cols => {
                        let attrs = xml::attrs(e, part)?;
                        read_col(&attrs, ctx, &mut layout);
                    }
                    "row" if in_data => {
                        let info = read_row(e, before..after, last_row, ctx)?;
                        let defaults = RowShape {
                            height: layout.row_default.height,
                            hidden: layout.row_default.hidden,
                            ..RowShape::default()
                        };
                        // Plain rows matter only among special unlisted ones.
                        if info.shape != RowShape::default() || defaults != RowShape::default() {
                            listed.push((info.r, info.shape));
                        }
                        last_row = Some(info.r);
                        next_col = 0;
                        if empty {
                            on_row(info);
                        } else {
                            row = Some(info);
                        }
                    }
                    "c" if in_data => {
                        let row_index = row
                            .as_ref()
                            .map(|r| r.r)
                            .ok_or_else(|| xml_error(part, "cell outside a row"))?;
                        let (at, xf, kind) = cell_attrs(e, row_index, next_col, ctx)?;
                        next_col = at.col + 1;
                        let pending = Pending {
                            at,
                            xf,
                            kind,
                            start: before,
                            tag: before..after,
                            value_text: None,
                            inline_text: None,
                            formula_text: None,
                            formula_attrs: None,
                            formula: None,
                            value: None,
                            collect_start: before,
                        };
                        if empty {
                            let info = finish(pending, after, ctx, &mut masters)?;
                            on_cell(info)?;
                        } else {
                            cell = Some(pending);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => {
                let local = e.local_name();
                let local: &str = local.as_ref();
                if let Some(c) = cell.as_mut() {
                    match local {
                        "v" if collect == Collect::Value => {
                            c.value_text = Some(std::mem::take(&mut buffer));
                            c.value = Some(c.collect_start..after);
                            collect = Collect::None;
                        }
                        "f" if collect == Collect::Formula => {
                            c.formula_text = Some(std::mem::take(&mut buffer));
                            c.formula = Some(c.collect_start..after);
                            collect = Collect::None;
                        }
                        "is" if collect == Collect::Inline => {
                            c.inline_text = Some(std::mem::take(&mut buffer));
                            c.value = Some(c.collect_start..after);
                            collect = Collect::None;
                        }
                        "rPh" => phonetic = phonetic.saturating_sub(1),
                        "t" => in_inline_t = false,
                        "c" => {
                            if let Some(pending) = cell.take() {
                                let info = finish(pending, after, ctx, &mut masters)?;
                                on_cell(info)?;
                            }
                            collect = Collect::None;
                        }
                        _ => {}
                    }
                    continue;
                }
                match local {
                    "sheetData" if in_data => {
                        in_data = false;
                        if let Some((tag, _, _)) = layout.sheet_data.clone() {
                            layout.sheet_data = Some((tag.clone(), tag.start..after, false));
                        }
                    }
                    "cols" if in_cols => {
                        in_cols = false;
                        if let Some(r) = layout.cols.as_mut() {
                            r.end = after;
                        }
                    }
                    "row" if in_data => {
                        if let Some(mut info) = row.take() {
                            info.span.end = after;
                            on_row(info);
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {
                let collecting = match collect {
                    Collect::Value | Collect::Formula => true,
                    Collect::Inline => in_inline_t,
                    Collect::None => false,
                };
                if collecting {
                    xml::push_text(&event, &mut buffer, part)?;
                }
            }
        }
    }
    if cell.is_some() || in_data {
        return Err(xml_error(part, "the sheet ends inside its data"));
    }
    parts::read(text, &mut layout, ctx)?;
    listed.sort_by_key(|r| r.0);
    crate::outline::rows(&listed, &mut layout.parts.outline.rows);
    let (heights, hidden) = parts::rows(listed, layout.row_default);
    layout.parts.heights = heights;
    layout.parts.hidden_rows = hidden;
    Ok(layout)
}

/// A row's attributes; `tag` is where its start tag is.
fn read_row(
    e: &BytesStart<'_>,
    tag: Range<usize>,
    last_row: Option<u32>,
    ctx: &Context<'_>,
) -> Result<RowInfo, Error> {
    let part = ctx.part;
    let mut r = last_row.map_or(0, |r| r + 1);
    let (mut style, mut height) = (None, None);
    let (mut custom_style, mut custom_height, mut hidden) = (false, false, false);
    let (mut level, mut folded) = (0, false);
    for a in e.attributes() {
        let a = a.map_err(|e| xml_error(part, e))?;
        let name = a.key.local_name();
        let name: &str = name.as_ref();
        let v = a.value.trim();
        match name {
            "r" => r = parse_index(v, part, "row")?,
            "s" => style = v.parse().ok(),
            "customFormat" => custom_style = parts::is_true(Some(v)),
            "ht" => height = parts::height(v),
            "customHeight" => custom_height = parts::is_true(Some(v)),
            "hidden" => hidden = parts::is_true(Some(v)),
            "outlineLevel" => level = crate::outline::level(Some(v)),
            "collapsed" => folded = parts::is_true(Some(v)),
            _ => {}
        }
    }
    if r >= ed_model::sheet_ops::MAX_ROWS {
        return Err(Error::Xml(format!(
            "{part}: row {} is outside the sheet",
            r + 1
        )));
    }
    Ok(RowInfo {
        r,
        style: style.filter(|s| custom_style && (*s as usize) < ctx.xf_count.max(1)),
        shape: RowShape {
            height: height.filter(|_| custom_height),
            hidden,
            level,
            folded,
        },
        span: tag.clone(),
        tag,
    })
}

fn set_start(cell: &mut Option<Pending>, at: usize) {
    if let Some(c) = cell.as_mut() {
        c.collect_start = at;
    }
}

fn prefix_of(e: &BytesStart<'_>) -> String {
    let name = e.name();
    let name: &str = name.as_ref();
    name.split_once(':')
        .map_or(String::new(), |(p, _)| format!("{p}:"))
}

pub(crate) fn attr(e: &BytesStart<'_>, local: &str, part: &str) -> Result<Option<String>, Error> {
    for a in e.attributes() {
        let a = a.map_err(|e| xml_error(part, e))?;
        let name = a.key.local_name();
        let name: &str = name.as_ref();
        if name == local {
            let v = a
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|e| xml_error(part, e))?;
            return Ok(Some(v.into_owned()));
        }
    }
    Ok(None)
}

fn parse_index(v: &str, part: &str, what: &str) -> Result<u32, Error> {
    let n: u32 = v
        .trim()
        .parse()
        .map_err(|_| xml_error(part, format!("bad {what} number {v:?}")))?;
    n.checked_sub(1)
        .ok_or_else(|| xml_error(part, format!("bad {what} number {v:?}")))
}

fn cell_attrs(
    e: &BytesStart<'_>,
    row: u32,
    next_col: u32,
    ctx: &Context<'_>,
) -> Result<(CellRef, u32, Kind), Error> {
    let part = ctx.part;
    let mut at = CellRef { row, col: next_col };
    let mut xf = 0u32;
    let mut kind = Kind::Number;
    for a in e.attributes() {
        let a = a.map_err(|e| xml_error(part, e))?;
        let name = a.key.local_name();
        let name: &str = name.as_ref();
        match name {
            "r" => {
                at = refs::parse_cell(a.value.trim())
                    .ok_or_else(|| xml_error(part, format!("bad cell reference {:?}", a.value)))?;
            }
            "s" => xf = a.value.trim().parse().unwrap_or(0),
            "t" => {
                kind = match a.value.as_ref() {
                    "s" => Kind::Shared,
                    "str" => Kind::Str,
                    "inlineStr" => Kind::Inline,
                    "b" => Kind::Bool,
                    "e" => Kind::Error,
                    "d" => Kind::Date,
                    _ => Kind::Number,
                }
            }
            _ => {}
        }
    }
    if at.col >= MAX_COLS {
        return Err(xml_error(part, "a cell lies outside the sheet"));
    }
    Ok((at, xf, kind))
}

fn formula_attrs(e: &BytesStart<'_>, part: &str) -> Result<FormulaAttrs, Error> {
    let kind = attr(e, "t", part)?;
    let range = attr(e, "ref", part)?.and_then(|v| parts::range(&v));
    let data_table = match kind.as_deref() {
        Some("dataTable") => tables_data::read(e, range, part)?,
        _ => None,
    };
    Ok(FormulaAttrs {
        kind,
        group: attr(e, "si", part)?.and_then(|v| v.trim().parse().ok()),
        range,
        data_table,
    })
}

fn read_col(attrs: &[(String, String)], ctx: &Context<'_>, layout: &mut Layout) {
    let num = |n| xml::get(attrs, n).and_then(|v| v.trim().parse::<u32>().ok());
    let (Some(min), Some(max)) = (num("min"), num("max")) else {
        return;
    };
    if min == 0 || min > max || min > MAX_COLS {
        return;
    }
    let max = max.min(MAX_COLS);
    let custom = matches!(xml::get(attrs, "customWidth"), Some("1" | "true"));
    let default = layout.default_width.unwrap_or(DEFAULT_WIDTH);
    let hidden = parts::is_true(xml::get(attrs, "hidden"));
    if hidden {
        layout.parts.hidden_cols.set(min - 1, max - 1, Some(()));
    }
    let level = crate::outline::level(xml::get(attrs, "outlineLevel"));
    let folded = parts::is_true(xml::get(attrs, "collapsed"));
    let cols = &mut layout.parts.outline.cols;
    crate::outline::add(cols, min - 1, max - 1, level, folded);
    if let Some(w) = xml::get(attrs, "width")
        .and_then(|w| w.trim().parse::<f64>().ok())
        .filter(|w| custom || *w != default)
        // Excel gives hidden columns no width.
        .filter(|w| !hidden || *w > 0.0)
    {
        for c in min - 1..max {
            layout.widths.insert(c, w);
        }
    }
    if let Some(id) = num("style").filter(|s| *s > 0 && (*s as usize) < ctx.xf_count.max(1)) {
        layout
            .col_styles
            .extend((min - 1..max).map(|c| (c, StyleId(id))));
    }
    let rest = attrs
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "min" | "max"))
        .cloned()
        .collect();
    layout.cols_info.push(ColInfo {
        min: min - 1,
        max: max - 1,
        attrs: rest,
    });
}

fn finish(
    p: Pending,
    end: usize,
    ctx: &Context<'_>,
    masters: &mut HashMap<u32, (CellRef, String)>,
) -> Result<CellInfo, Error> {
    let part = ctx.part;
    let value = match (p.kind, &p.value_text, &p.inline_text) {
        (Kind::Inline, _, Some(t)) => CellValue::Text(xml::decode_xstring(t)),
        (Kind::Inline, None, None) => CellValue::Empty,
        (_, None, _) => CellValue::Empty,
        (Kind::Shared, Some(v), _) => {
            let i: usize = v
                .trim()
                .parse()
                .map_err(|_| xml_error(part, format!("bad shared string index {v:?}")))?;
            let t = ctx
                .strings
                .text
                .get(i)
                .ok_or_else(|| xml_error(part, format!("shared string {i} does not exist")))?;
            CellValue::Text(t.clone())
        }
        (Kind::Str | Kind::Inline, Some(v), _) => CellValue::Text(xml::decode_xstring(v)),
        (Kind::Bool, Some(v), _) => CellValue::Bool(matches!(v.trim(), "1" | "true")),
        (Kind::Error, Some(v), _) => CellValue::Error(v.trim().to_string()),
        (Kind::Date, Some(v), _) => match iso_to_serial(v.trim(), ctx.date1904) {
            Some(n) => CellValue::Number(n),
            None => CellValue::Text(v.clone()),
        },
        (Kind::Number, Some(v), _) => {
            if v.trim().is_empty() {
                CellValue::Empty
            } else {
                CellValue::Number(
                    v.trim()
                        .parse()
                        .map_err(|_| xml_error(part, format!("bad number {v:?}")))?,
                )
            }
        }
    };
    let mut shared = None;
    let formula = match (&p.formula_attrs, p.formula_text) {
        (Some(attrs), _) if attrs.data_table.is_some() => attrs.data_table.clone(),
        (Some(attrs), Some(text)) => {
            let text = xml::decode_xstring(&text);
            if attrs.kind.as_deref() == Some("shared")
                && let Some(si) = attrs.group
            {
                if !text.is_empty() && (attrs.range.is_some() || !masters.contains_key(&si)) {
                    masters.insert(si, (p.at, text.clone()));
                    shared = Some((si, true));
                    Some(text)
                } else if let Some((anchor, master)) = masters.get(&si) {
                    shared = Some((si, false));
                    let dr = i64::from(p.at.row) - i64::from(anchor.row);
                    let dc = i64::from(p.at.col) - i64::from(anchor.col);
                    Some(refs::translate(master, dr, dc))
                } else {
                    (!text.is_empty()).then_some(text)
                }
            } else {
                (!text.is_empty()).then_some(text)
            }
        }
        _ => None,
    };
    let formula = formula.map(formulas::shown);
    let spill = p.formula_attrs.as_ref().and_then(|a| {
        let range = a
            .range
            .filter(|r| (r.top, r.left) == (p.at.row, p.at.col))?;
        let array = matches!(a.kind.as_deref(), Some("array" | "dataTable")) && formula.is_some();
        array.then(|| arrays::size_only(range))
    });
    let style = if (p.xf as usize) < ctx.xf_count.max(1) {
        p.xf
    } else {
        0
    };
    Ok(CellInfo {
        at: p.at,
        cell: Cell {
            value,
            formula,
            style: StyleId(style),
            spill,
        },
        xf: p.xf,
        kind: p.kind,
        span: p.start..end,
        tag: p.tag,
        formula: p.formula,
        value: p.value,
        shared,
    })
}

/// Days since 1 March of year 0, proleptic Gregorian.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe
}

/// An ISO 8601 date or date-time as an Excel serial number.
pub(crate) fn iso_to_serial(s: &str, date1904: bool) -> Option<f64> {
    let s = s.trim_end_matches('Z');
    let (date, time) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    let valid = (1..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d);
    if !valid || parts.next().is_some() {
        return None;
    }
    let epoch = if date1904 {
        days_from_civil(1904, 1, 1)
    } else {
        days_from_civil(1899, 12, 30)
    };
    let mut serial = (days_from_civil(y, m, d) - epoch) as f64;
    if let Some(t) = time {
        let mut tp = t.split(':');
        let h: f64 = tp.next()?.parse().ok()?;
        let mi: f64 = tp.next().unwrap_or("0").parse().ok()?;
        let se: f64 = tp.next().unwrap_or("0").parse().ok()?;
        serial += (h * 3600.0 + mi * 60.0 + se) / 86_400.0;
    }
    Some(serial)
}

/// Reads a worksheet into a model sheet.
pub(crate) fn read(
    text: &str,
    ctx: &Context<'_>,
    name: String,
) -> Result<(Sheet, Vec<RawLink>), Error> {
    let mut cells = BTreeMap::new();
    let mut row_styles = BTreeMap::new();
    let layout = scan(
        text,
        ctx,
        |r| {
            if let Some(s) = r.style {
                row_styles.insert(r.r, StyleId(s));
            }
        },
        |info| {
            cells.insert(info.at, info.cell);
            Ok(())
        },
    )?;
    let (rules, validations) = layout.parts.rules.model();
    let mut sheet = Sheet {
        name,
        cells,
        col_widths: layout.widths,
        col_styles: layout.col_styles,
        row_styles,
        row_heights: layout.parts.heights,
        hidden_rows: layout.parts.hidden_rows,
        hidden_cols: layout.parts.hidden_cols,
        outline: layout.parts.outline,
        merges: layout.parts.merges,
        frozen: layout.parts.frozen,
        filter: layout.parts.filter,
        page: layout.parts.page,
        screen: layout.parts.screen,
        spot: layout.parts.spot,
        tab: layout.parts.tab,
        rules,
        validations,
        sparks: layout.parts.sparks,
        protection: layout.parts.protection,
        scenarios: layout.parts.scenarios,
        ..Sheet::default()
    };
    arrays::absorb(&mut sheet);
    Ok((sheet, layout.parts.links))
}

/// What a patch did.
pub(crate) struct Patched {
    pub text: String,
    /// Values or formulas changed, so the workbook must be recalculated.
    pub values_changed: bool,
}

/// Writes `model` over the worksheet `text`. Returns `None` when the sheet
/// already says what the model says.
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch(
    text: &str,
    ctx: &Context<'_>,
    model: &Sheet,
    links: &Links,
    formulas: SheetFormulas<'_>,
    styles: &mut StyleWriter<'_>,
    strings: &mut StringWriter<'_>,
    dynamic: &mut Dynamic,
) -> Result<Option<Patched>, Error> {
    let part = ctx.part;
    let model_cells = arrays::listed(model);
    let mut rows: Vec<RowInfo> = Vec::new();
    let mut infos: Vec<CellInfo> = Vec::new();
    let layout = scan(
        text,
        ctx,
        |r| rows.push(r),
        |c| {
            infos.push(c);
            Ok(())
        },
    )?;
    let mut base: BTreeMap<CellRef, usize> = BTreeMap::new();
    for (i, info) in infos.iter().enumerate() {
        base.insert(info.at, i);
    }
    let cells_changed = base.len() != model_cells.len()
        || model_cells
            .iter()
            .any(|(at, c)| base.get(at).is_none_or(|&i| infos[i].cell != *c));
    // Whether anything a formula could see changed, not only styles.
    let content = |c: &Cell| c.value != CellValue::Empty || c.formula.is_some();
    let values_changed = model_cells.iter().any(|(at, c)| match base.get(at) {
        Some(&i) => infos[i].cell.value != c.value || infos[i].cell.formula != c.formula,
        None => content(c),
    }) || infos
        .iter()
        .any(|i| content(&i.cell) && !model_cells.contains_key(&i.at));
    let mut row_formats: BTreeMap<u32, StyleId> = BTreeMap::new();
    for r in &rows {
        if let Some(s) = r.style {
            row_formats.insert(r.r, StyleId(s));
        }
    }
    let old = &layout.parts;
    let (was, now) = (&old.outline, &model.outline);
    let shapes_changed = old.heights != model.row_heights
        || old.hidden_rows != model.hidden_rows
        || (&was.rows.levels, &was.rows.folded) != (&now.rows.levels, &now.rows.folded);
    let rows_changed = row_formats != model.row_styles || shapes_changed;
    let cols_changed = layout.widths != model.col_widths
        || layout.col_styles != model.col_styles
        || old.hidden_cols != model.hidden_cols
        || (&was.cols.levels, &was.cols.folded) != (&now.cols.levels, &now.cols.folded);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    parts::patch(
        text, &layout, model, part, links, formulas, styles, &mut edits,
    )?;
    if !cells_changed && !rows_changed && !cols_changed && edits.is_empty() {
        return Ok(None);
    }
    let plan = match shapes_changed {
        true => RowPlan::new(model),
        false => RowPlan {
            default: layout.row_default,
            list_until: 0,
        },
    };
    let new_default = plan.default != layout.row_default;
    let depth = (now.rows.depth(), now.cols.depth());
    if new_default || depth != (was.rows.depth(), was.cols.depth()) {
        plan.put_format_pr(text, &layout, depth, part, &mut edits)?;
    }

    if cells_changed || rows_changed {
        let Some((data_tag, data_span, data_empty)) = layout.sheet_data.clone() else {
            return Err(xml_error(part, "the sheet has no <sheetData>"));
        };
        let p = layout.prefix.as_str();
        let broken: HashSet<u32> = infos
            .iter()
            .filter_map(|info| match info.shared {
                Some((si, true)) => {
                    let m = model_cells.get(&info.at);
                    let intact = m.is_some_and(|m| m.formula == info.cell.formula)
                        && base
                            .get(&info.at)
                            .is_some_and(|&i| infos[i].span == info.span);
                    (!intact).then_some(si)
                }
                _ => None,
            })
            .collect();
        let in_broken = |info: &CellInfo| info.shared.is_some_and(|(si, _)| broken.contains(&si));

        let mut row_tags: BTreeMap<u32, Vec<&RowInfo>> = BTreeMap::new();
        for r in &rows {
            row_tags.entry(r.r).or_default().push(r);
        }
        let mut row_numbers: BTreeSet<u32> = row_tags.keys().copied().collect();
        row_numbers.extend(model_cells.keys().map(|at| at.row));
        row_numbers.extend(model.row_styles.keys());
        if shapes_changed {
            row_numbers.extend(plan.special(model));
        }
        // Cells as written in each row element, to spot duplicates.
        let mut written_per_row: HashMap<u32, usize> = HashMap::new();
        for info in &infos {
            *written_per_row.entry(info.at.row).or_default() += 1;
        }

        let mut out = String::with_capacity(data_span.len() + 64 * model_cells.len());
        let open = &text[data_tag.clone()];
        if data_empty {
            out.push_str(open.trim_end_matches("/>"));
            out.push('>');
        } else {
            out.push_str(open);
        }
        for r in row_numbers {
            let lo = CellRef { row: r, col: 0 };
            let hi = CellRef {
                row: r,
                col: MAX_COLS,
            };
            let originals: Vec<&CellInfo> = base.range(lo..hi).map(|(_, &i)| &infos[i]).collect();
            let mine: Vec<(&CellRef, &Cell)> = model_cells.range(lo..hi).collect();
            let tags = row_tags.get(&r);
            let single = tags.is_some_and(|t| t.len() == 1)
                && written_per_row.get(&r).copied().unwrap_or(0) == originals.len();
            let format = model.row_styles.get(&r).copied();
            let old_format = row_formats.get(&r).copied();
            let shape = RowShape {
                height: model.row_heights.get(r),
                hidden: model.hidden_rows.contains(r),
                level: now.rows.level(r),
                folded: now.rows.folded.contains(r),
            };
            let old_shape = tags.map(|t| t[0].shape);
            let unchanged = single
                && format == old_format
                && old_shape == Some(shape)
                && !new_default
                && originals.len() == mine.len()
                && originals
                    .iter()
                    .zip(&mine)
                    .all(|(o, (at, c))| o.at == **at && o.cell == **c && !in_broken(o));
            if unchanged && let Some(t) = tags {
                out.push_str(&text[t[0].span.clone()]);
                continue;
            }
            let mut changes = vec![("spans", None)];
            let groups = crate::outline::attrs(shape.level, shape.folded);
            if old_shape.is_none_or(|o| (o.level, o.folded) != (shape.level, shape.folded)) {
                changes.extend(groups.iter().map(|(k, v)| (*k, v.as_deref())));
            }
            let points;
            if shape != old_shape.unwrap_or_default() || new_default || tags.is_none() {
                changes.push(("hidden", shape.hidden.then_some("1")));
                if shape.height.is_some() || old_shape.is_some_and(|o| o.height.is_some()) {
                    points = shape.height.map(xml::number);
                    changes.push(("ht", points.as_deref()));
                    changes.push(("customHeight", points.as_ref().map(|_| "1")));
                } else if plan.default.height.is_some() {
                    // Not the default height, but the one its content needs.
                    changes.push(("ht", Some("15")));
                }
            }
            // A height Excel fitted no longer fits; without it Excel fits the
            // row again. A height the user set stays.
            let restyled = format != old_format
                || mine.iter().any(|(at, c)| {
                    let old = base.get(at).map(|&i| infos[i].cell.style);
                    old.unwrap_or_default() != c.style
                });
            if restyled
                && !changes.iter().any(|c| c.0 == "ht")
                && let Some(t) = tags
            {
                let attrs = xml::tag_attrs(&text[t[0].tag.clone()], part)?;
                if !matches!(xml::get(&attrs, "customHeight"), Some("1" | "true")) {
                    changes.push(("ht", None));
                }
            }
            let format_id;
            if format != old_format {
                match format {
                    Some(style) => {
                        let original = old_format.map(|s| s.0 as usize);
                        format_id = styles.xf_for(style.0 as usize, original)?.to_string();
                        changes.push(("s", Some(format_id.as_str())));
                        changes.push(("customFormat", Some("1")));
                    }
                    None => changes.extend([("s", None), ("customFormat", None)]),
                }
            }
            let bare = format!("<{p}row r=\"{}\">", r + 1);
            let row_tag = tags.map_or(bare.as_str(), |t| &text[t[0].tag.clone()]);
            let row_tag = xml::set_attrs(row_tag, &changes, part)?;
            let mut cells_xml = String::new();
            let mut by_col: BTreeMap<u32, (Option<&CellInfo>, Option<&Cell>)> = BTreeMap::new();
            for o in &originals {
                by_col.entry(o.at.col).or_default().0 = Some(o);
            }
            for (at, c) in &mine {
                by_col.entry(at.col).or_default().1 = Some(c);
            }
            for (col, (orig, cell)) in by_col {
                let Some(cell) = cell else { continue };
                match orig {
                    Some(o) if o.cell == *cell && !in_broken(o) => {
                        cells_xml.push_str(&text[o.span.clone()]);
                    }
                    _ => {
                        let at = CellRef { row: r, col };
                        let group_broken = orig.is_some_and(in_broken);
                        let target = Target {
                            at,
                            cell,
                            orig,
                            group_broken,
                        };
                        write_cell(
                            &mut cells_xml,
                            text,
                            p,
                            &target,
                            styles,
                            strings,
                            formulas,
                            dynamic,
                            part,
                        )?;
                    }
                }
            }
            let row_tag = row_tag.trim_end_matches("/>").trim_end_matches('>');
            if cells_xml.is_empty() {
                let special = shape != RowShape::default() || r < plan.list_until;
                if tags.is_some() || format.is_some() || special {
                    out.push_str(row_tag);
                    out.push_str("/>");
                }
            } else {
                out.push_str(row_tag);
                out.push('>');
                out.push_str(&cells_xml);
                out.push_str(&format!("</{p}row>"));
            }
        }
        out.push_str(&format!("</{p}sheetData>"));
        edits.push((data_span, out));

        if let Some(dim) = layout.dimension.clone() {
            let tag = xml::set_attrs(
                &text[dim.clone()],
                &[("ref", Some(&dimension(&model_cells)))],
                part,
            )?;
            edits.push((dim, tag));
        }
    }
    if cols_changed {
        let cols = cols_xml(&layout, model, styles)?;
        match layout.cols.clone() {
            Some(range) => edits.push((range, cols)),
            None => {
                let at = layout
                    .sheet_data
                    .as_ref()
                    .map(|(tag, _, _)| tag.start)
                    .ok_or_else(|| xml_error(part, "the sheet has no <sheetData>"))?;
                edits.push((at..at, cols));
            }
        }
    }
    Ok(Some(Patched {
        text: xml::splice(text, edits),
        values_changed,
    }))
}

/// An error the file format has. Excel writes newer ones as `#VALUE!` too.
fn known_error(e: &str) -> &str {
    let known = [
        "#NULL!",
        "#DIV/0!",
        "#VALUE!",
        "#REF!",
        "#NAME?",
        "#NUM!",
        "#N/A",
        "#GETTING_DATA",
    ];
    if known.contains(&e) { e } else { "#VALUE!" }
}

fn dimension(cells: &BTreeMap<CellRef, Cell>) -> String {
    let mut keys = cells.keys();
    let Some(first) = keys.next() else {
        return "A1".into();
    };
    let (mut r0, mut c0, mut r1, mut c1) = (first.row, first.col, first.row, first.col);
    for at in cells.keys() {
        r0 = r0.min(at.row);
        r1 = r1.max(at.row);
        c0 = c0.min(at.col);
        c1 = c1.max(at.col);
    }
    let a = refs::cell_name(CellRef { row: r0, col: c0 });
    let b = refs::cell_name(CellRef { row: r1, col: c1 });
    if a == b { a } else { format!("{a}:{b}") }
}

/// A cell to write, with what the file had there.
struct Target<'a> {
    at: CellRef,
    cell: &'a Cell,
    orig: Option<&'a CellInfo>,
    /// Its shared-formula group lost its master formula, so the cell must
    /// spell out its own.
    group_broken: bool,
}

#[allow(clippy::too_many_arguments)]
fn write_cell(
    out: &mut String,
    text: &str,
    p: &str,
    target: &Target<'_>,
    styles: &mut StyleWriter<'_>,
    strings: &mut StringWriter<'_>,
    formulas: SheetFormulas<'_>,
    dynamic: &mut Dynamic,
    part: &str,
) -> Result<(), Error> {
    let Target {
        at,
        cell,
        orig,
        group_broken,
    } = *target;
    let base = orig.map(|o| &o.cell);
    let xf = match (orig, base) {
        (Some(o), Some(b)) if b.style == cell.style => o.xf,
        _ => styles.xf_for(cell.style.0 as usize, orig.map(|o| o.xf as usize))?,
    };
    let formula_same = base.is_some_and(|b| b.formula == cell.formula && b.spill == cell.spill);
    let value_same = base
        .is_some_and(|b| b.value == cell.value && b.formula.is_some() == cell.formula.is_some());

    let mut formula_xml = String::new();
    let data_table = cell
        .formula
        .as_deref()
        .and_then(|f| tables_data::written(f, cell, at));
    if let Some(attrs) = &data_table
        && !formula_same
    {
        if let Some(attrs) = attrs {
            formula_xml = format!("<{p}f {attrs}/>");
        }
    } else if let Some(f) = &cell.formula {
        match orig.and_then(|o| o.formula.clone()) {
            Some(range) if formula_same && !group_broken => {
                formula_xml.push_str(&text[range]);
            }
            _ => {
                let array = cell.spill.as_ref().map_or(String::new(), |s| {
                    let to = CellRef {
                        row: at.row + s.rows.max(1) - 1,
                        col: at.col + s.cols.max(1) - 1,
                    };
                    let range = CellRange {
                        top: at.row,
                        left: at.col,
                        bottom: to.row,
                        right: to.col,
                    };
                    format!(" t=\"array\" ref=\"{}\"", parts::range_name(&range))
                });
                formula_xml.push_str(&format!(
                    "<{p}f{array}>{}</{p}f>",
                    xml::escape_text(&xml::encode_xstring(&formulas.text(f, at)))
                ));
            }
        }
    }
    let (kind, value_xml) = match orig {
        Some(o) if value_same => (
            o.kind.attr().map(str::to_string),
            o.value
                .clone()
                .map_or(String::new(), |r| text[r].to_string()),
        ),
        _ => match &cell.value {
            CellValue::Empty => (None, String::new()),
            CellValue::Number(n) if n.is_finite() => {
                (None, format!("<{p}v>{}</{p}v>", xml::number(*n)))
            }
            CellValue::Number(_) => (Some("e".into()), format!("<{p}v>#NUM!</{p}v>")),
            CellValue::Bool(b) => (
                Some("b".into()),
                format!("<{p}v>{}</{p}v>", if *b { 1 } else { 0 }),
            ),
            CellValue::Error(e) => (
                Some("e".into()),
                format!("<{p}v>{}</{p}v>", xml::escape_text(known_error(e))),
            ),
            CellValue::Text(t) if cell.formula.is_some() => (
                Some("str".into()),
                format!("<{p}v>{}</{p}v>", xml::escape_text(&xml::encode_xstring(t))),
            ),
            CellValue::Text(t) => (
                Some("s".into()),
                format!("<{p}v>{}</{p}v>", strings.index(t)),
            ),
        },
    };

    // Keep attributes the model does not know, except ones tied to what changed.
    let mut extra = String::new();
    if let Some(o) = orig {
        for (k, v) in xml::tag_attrs(&text[o.tag.clone()], part)? {
            let keep = match xml::local_of(&k) {
                "r" | "s" | "t" => false,
                "cm" => formula_same,
                "vm" => value_same,
                _ => true,
            };
            if keep {
                extra.push_str(&format!(" {k}=\"{}\"", xml::escape_attr(&v)));
            }
        }
    }
    if cell.spill.is_some() && !formula_same && data_table.is_none() {
        dynamic.used = true;
        extra.push_str(&format!(" cm=\"{}\"", dynamic.cm));
    }
    out.push_str(&format!("<{p}c r=\"{}\"", refs::cell_name(at)));
    if xf != 0 {
        out.push_str(&format!(" s=\"{xf}\""));
    }
    if let Some(k) = kind {
        out.push_str(&format!(" t=\"{k}\""));
    }
    out.push_str(&extra);
    if formula_xml.is_empty() && value_xml.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        out.push_str(&formula_xml);
        out.push_str(&value_xml);
        out.push_str(&format!("</{p}c>"));
    }
    Ok(())
}

/// The `<cols>` element for the model's widths and column formats, keeping
/// each column's other attributes (hidden, outline level).
fn cols_xml(layout: &Layout, model: &Sheet, styles: &mut StyleWriter<'_>) -> Result<String, Error> {
    type State = (Vec<(String, String)>, Option<f64>);
    let mut columns: BTreeMap<u32, State> = BTreeMap::new();
    for info in &layout.cols_info {
        for c in info.min..=info.max {
            let other: Vec<(String, String)> = info
                .attrs
                .iter()
                .filter(|(k, _)| k != "width")
                .cloned()
                .collect();
            columns.insert(c, (other, None));
        }
    }
    let mut keys: BTreeSet<u32> = columns.keys().copied().collect();
    keys.extend(model.col_widths.keys().copied());
    keys.extend(model.col_styles.keys().copied());
    for r in model.hidden_cols.runs() {
        keys.extend(r.first..=r.last);
    }
    let (was, now) = (&layout.parts.outline.cols, &model.outline.cols);
    for r in now.levels.runs() {
        keys.extend(r.first..=r.last);
    }
    for r in now.folded.runs() {
        keys.extend(r.first..=r.last);
    }
    let mut list: Vec<(u32, State)> = Vec::new();
    for c in keys {
        let (mut other, _) = columns.remove(&c).unwrap_or_default();
        let width = model.col_widths.get(&c).copied();
        if width != layout.widths.get(&c).copied() {
            other.retain(|(k, _)| k != "customWidth" && k != "bestFit");
            if width.is_some() {
                other.push(("customWidth".into(), "1".into()));
            }
        }
        let hidden = model.hidden_cols.contains(c);
        if hidden != layout.parts.hidden_cols.contains(c) {
            other.retain(|(k, _)| k != "hidden");
            if hidden {
                other.push(("hidden".into(), "1".into()));
            }
        }
        let group = (now.level(c), now.folded.contains(c));
        if group != (was.level(c), was.folded.contains(c)) {
            for (name, value) in crate::outline::attrs(group.0, group.1) {
                other.retain(|(k, _)| k != name);
                other.extend(value.map(|v| (name.to_owned(), v)));
            }
        }
        let format = model.col_styles.get(&c).copied();
        let old_format = layout.col_styles.get(&c).copied();
        if format != old_format {
            other.retain(|(k, _)| k != "style");
            if let Some(style) = format {
                let id = styles.xf_for(style.0 as usize, old_format.map(|s| s.0 as usize))?;
                other.push(("style".into(), id.to_string()));
            }
        }
        if width.is_none() && other.is_empty() {
            continue;
        }
        list.push((c, (other, width)));
    }
    let p = &layout.prefix;
    if list.is_empty() {
        return Ok(String::new());
    }
    let mut out = format!("<{p}cols>");
    let mut i = 0;
    while i < list.len() {
        let (start, state) = &list[i];
        let mut j = i;
        while j + 1 < list.len() && list[j + 1].0 == list[j].0 + 1 && list[j + 1].1 == *state {
            j += 1;
        }
        out.push_str(&format!(
            "<{p}col min=\"{}\" max=\"{}\"",
            start + 1,
            list[j].0 + 1
        ));
        // Excel hides a column whose element has no width.
        let width = state.1.or(layout.default_width).unwrap_or(DEFAULT_WIDTH);
        out.push_str(&format!(" width=\"{}\"", xml::number(width)));
        for (k, v) in &state.0 {
            out.push_str(&format!(" {k}=\"{}\"", xml::escape_attr(v)));
        }
        out.push_str("/>");
        i = j + 1;
    }
    out.push_str(&format!("</{p}cols>"));
    Ok(out)
}
