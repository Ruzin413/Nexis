//! The records of pivot tables: a definition with the fields and their
//! different values, and a part with the records.

use std::collections::HashMap;
use std::sync::Arc;

use ed_formula::date::{serial_from_ymd, ymd_from_serial};
use ed_model::sheet::{CacheColumn, CellValue, Pivot, PivotCache, PivotField, PivotGroup};
use ed_opc::Package;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::links;
use crate::parts::{is_true, range};
use crate::refs::{cell_name, parse_cell, quote_sheet};
use crate::xml::{self, Node, escape_attr, xml_error};
use crate::{Error, MAIN_NS};

/// Records that would not fit into the memory of a small computer.
const MAX_VALUES: usize = 50_000_000;

/// What several pivot tables can share: records, and how they are grouped.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cache {
    /// As formulas write it; empty when it is not in this workbook.
    pub source: String,
    /// Only the names and groupings count here.
    pub fields: Vec<PivotField>,
    pub data: Arc<PivotCache>,
    /// Whether the file lists the values of the field.
    pub listed: Vec<bool>,
    /// For every field, how many items pivot tables can point at.
    pub items: Vec<usize>,
    pub locked: Option<String>,
}

/// A value to look up. Text counts without case.
#[derive(PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Blank,
    Number(u64),
    Text(String),
    Bool(bool),
    Error(String),
}

impl Key {
    pub fn of(v: &CellValue) -> Key {
        match v {
            CellValue::Empty => Key::Blank,
            CellValue::Number(n) => Key::Number((n + 0.0).to_bits()),
            CellValue::Text(t) => Key::Text(t.to_lowercase()),
            CellValue::Bool(b) => Key::Bool(*b),
            CellValue::Error(e) => Key::Error(e.clone()),
        }
    }
}

#[derive(Default)]
struct Column {
    items: Vec<CellValue>,
    known: HashMap<Key, u32>,
    /// For every value the definition lists, its place in `items`.
    shared: Vec<u32>,
    index: Vec<u32>,
}

impl Column {
    fn item(&mut self, value: CellValue) -> u32 {
        let next = self.items.len() as u32;
        let i = *self.known.entry(Key::of(&value)).or_insert(next);
        if i == next {
            self.items.push(value);
        }
        i
    }
}

pub(crate) fn read(
    package: &Package,
    part: &str,
    format: &dyn Fn(u32) -> String,
    date1904: bool,
) -> Result<Cache, Error> {
    let bytes = package.part(part).ok_or(Error::Missing("pivot cache"))?;
    let text = xml::utf8(bytes, part)?;
    let root = xml::root(text, part)?;
    let mut out = Cache::default();
    let mut lock = |why: &str| {
        out.locked.get_or_insert_with(|| why.to_owned());
    };
    let mut columns: Vec<Column> = Vec::new();
    let mut formats = Vec::new();
    for node in xml::children(text, &root, part)? {
        match node.local.as_str() {
            "cacheSource" => match read_source(text, &node, part)? {
                Some(source) => out.source = source,
                None => lock("Its data is not in this workbook."),
            },
            "cacheFields" => {
                for (i, f) in xml::children(text, &node, part)?.iter().enumerate() {
                    let field = read_field(text, f, i, date1904, part)?;
                    if let Some(why) = field.locked {
                        lock(why);
                    }
                    if field.in_records {
                        if columns.len() != i {
                            lock("Its fields are in an unusual order.");
                        }
                        columns.push(field.column);
                        formats.push(match field.format {
                            0 => String::new(),
                            id => format(id),
                        });
                    }
                    out.fields.push(field.field);
                    out.listed.push(field.listed);
                    out.items.push(field.items);
                }
            }
            "extLst" => {}
            _ => lock("It uses calculated items or a data model."),
        }
    }
    let records = links::linked(package, part, "/pivotCacheRecords")?;
    let bytes = records.as_ref().and_then(|(_, p)| package.part(p));
    let mut count = 0;
    if let (Some((_, part)), Some(bytes)) = (&records, bytes) {
        count = read_records(xml::utf8(bytes, part)?, &mut columns, date1904, part)?;
    }
    let columns = columns
        .into_iter()
        .zip(formats)
        .map(|(c, format)| CacheColumn {
            items: c.items,
            index: c.index,
            format,
        });
    out.data = Arc::new(PivotCache {
        records: count,
        columns: columns.collect(),
    });
    Ok(out)
}

/// The data as formulas write it. `None` when it is elsewhere.
fn read_source(text: &str, node: &Node, part: &str) -> Result<Option<String>, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    if xml::get(&attrs, "type") != Some("worksheet") {
        return Ok(None);
    }
    for source in xml::children(text, node, part)? {
        if source.local != "worksheetSource" {
            continue;
        }
        let attrs = xml::tag_attrs(source.tag(text), part)?;
        if xml::get(&attrs, "id").is_some() {
            return Ok(None);
        }
        let sheet = xml::get(&attrs, "sheet").map(quote_sheet);
        if let (Some(sheet), Some(r)) = (&sheet, xml::get(&attrs, "ref").and_then(range)) {
            let corner = |row, col| {
                let name = cell_name(ed_model::sheet::CellRef { row, col });
                let digits = name.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
                format!("${}${}", &name[..digits], &name[digits..])
            };
            let (a, b) = (corner(r.top, r.left), corner(r.bottom, r.right));
            return Ok(Some(format!("{sheet}!{a}:{b}")));
        }
        return Ok(xml::get(&attrs, "name").map(str::to_owned));
    }
    Ok(None)
}

/// The attributes that name `source`.
pub(crate) fn source_attrs(source: &str) -> [(&'static str, Option<String>); 3] {
    let range = source.rsplit_once('!').and_then(|(sheet, cells)| {
        let cells = cells.replace('$', "");
        let mut corners = cells.split(':');
        corners.all(|c| parse_cell(c).is_some()).then_some(())?;
        let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
            Some(quoted) => quoted.replace("''", "'"),
            None => sheet.to_owned(),
        };
        Some((sheet, cells))
    });
    match range {
        Some((sheet, cells)) => [("ref", Some(cells)), ("sheet", Some(sheet)), ("name", None)],
        None => [
            ("ref", None),
            ("sheet", None),
            ("name", Some(source.to_owned())),
        ],
    }
}

struct Field {
    field: PivotField,
    column: Column,
    format: u32,
    listed: bool,
    items: usize,
    in_records: bool,
    locked: Option<&'static str>,
}

fn read_field(
    text: &str,
    node: &Node,
    place: usize,
    date1904: bool,
    part: &str,
) -> Result<Field, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let get = |name| xml::get(&attrs, name);
    let mut out = Field {
        field: PivotField {
            name: xml::decode_xstring(get("name").unwrap_or_default()),
            ..PivotField::default()
        },
        column: Column::default(),
        format: get("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0),
        listed: false,
        items: 0,
        in_records: get("databaseField").is_none_or(|v| is_true(Some(v))),
        locked: get("formula").map(|_| "It uses a calculated field."),
    };
    for child in xml::children(text, node, part)? {
        match child.local.as_str() {
            "sharedItems" => {
                let mut reader = Reader::from_str(&text[child.inner()]);
                loop {
                    match reader.read_event().map_err(|e| xml_error(part, e))? {
                        Event::Start(e) | Event::Empty(e) => {
                            if let Some(v) = read_value(&e, date1904, part)? {
                                let i = out.column.item(v);
                                out.column.shared.push(i);
                            }
                        }
                        Event::Eof => break,
                        _ => {}
                    }
                }
                out.items = out.column.shared.len();
                out.listed = out.items > 0;
            }
            "fieldGroup" => {
                let attrs = xml::tag_attrs(child.tag(text), part)?;
                let base = xml::get(&attrs, "base").and_then(|v| v.parse::<usize>().ok());
                for c in xml::children(text, &child, part)? {
                    match c.local.as_str() {
                        "rangePr" => match read_group(&xml::tag_attrs(c.tag(text), part)?) {
                            Some(group) => out.field.group = group,
                            None => out.locked = Some("It uses an unusual grouping."),
                        },
                        "groupItems" => out.items = xml::children(text, &c, part)?.len(),
                        _ => out.locked = Some("It uses groups made by hand."),
                    }
                }
                if out.field.group != PivotGroup::None {
                    out.field.base = base.filter(|b| *b != place);
                }
            }
            _ => {}
        }
    }
    if !out.in_records && out.field.base.is_none() {
        out.locked.get_or_insert("It uses a calculated field.");
    }
    Ok(out)
}

fn read_group(attrs: &[(String, String)]) -> Option<PivotGroup> {
    let number = |name| xml::get(attrs, name).and_then(|v| v.parse::<f64>().ok());
    let auto = |name| xml::get(attrs, name).is_none_or(|v| is_true(Some(v)));
    let interval = number("groupInterval").unwrap_or(1.0);
    let group = match xml::get(attrs, "groupBy") {
        None | Some("range") => {
            let end = |auto_name, name| (!auto(auto_name)).then(|| number(name)).flatten();
            return (interval > 0.0 && interval.is_finite()).then_some(PivotGroup::Steps {
                start: end("autoStart", "startNum"),
                end: end("autoEnd", "endNum"),
                step: interval,
            });
        }
        Some("days") => PivotGroup::Days,
        Some("months") => PivotGroup::Months,
        Some("quarters") => PivotGroup::Quarters,
        Some("years") => PivotGroup::Years,
        _ => return None,
    };
    (interval == 1.0 && auto("autoStart") && auto("autoEnd")).then_some(group)
}

/// `None` for an element that is no value.
fn read_value(e: &BytesStart<'_>, date1904: bool, part: &str) -> Result<Option<CellValue>, Error> {
    let name = e.local_name();
    let kind = name.as_ref();
    if kind == "m" {
        return Ok(Some(CellValue::Empty));
    }
    if !matches!(kind, "s" | "n" | "d" | "b" | "e") {
        return Ok(None);
    }
    let attrs = xml::attrs(e, part)?;
    let v = xml::get(&attrs, "v").unwrap_or_default();
    let number = |n: Option<f64>| match n.filter(|n| n.is_finite()) {
        Some(n) => CellValue::Number(n),
        None => CellValue::Empty,
    };
    Ok(Some(match kind {
        "n" => number(v.trim().parse().ok()),
        "d" => number(serial(v, date1904)),
        "b" => CellValue::Bool(is_true(Some(v))),
        "e" => CellValue::Error(v.to_owned()),
        _ => CellValue::Text(xml::decode_xstring(v)),
    }))
}

/// The number of a date such as `2024-03-05T13:30:00`.
fn serial(text: &str, date1904: bool) -> Option<f64> {
    let (day, time) = text.split_once('T').unwrap_or((text, ""));
    let mut parts = day.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    let day = serial_from_ymd(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?, date1904)?;
    let mut seconds = 0.0;
    for (t, unit) in time
        .trim_end_matches('Z')
        .split(':')
        .zip([3600.0, 60.0, 1.0])
    {
        if !t.is_empty() {
            seconds += t.parse::<f64>().ok()? * unit;
        }
    }
    Some(day as f64 + seconds / 86_400.0)
}

fn iso(serial: f64, date1904: bool) -> Option<String> {
    let seconds = ((serial - serial.floor()) * 86_400.0).round() as u32;
    let day = serial.floor() as i64 + i64::from(seconds == 86_400);
    let (y, m, d) = ymd_from_serial(day, date1904)?;
    let s = seconds % 86_400;
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    Some(format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}"))
}

/// Reads the records into the columns and returns how many there are.
fn read_records(
    text: &str,
    columns: &mut [Column],
    date1904: bool,
    part: &str,
) -> Result<usize, Error> {
    let mut reader = Reader::from_str(text);
    let (mut records, mut at) = (0usize, 0usize);
    loop {
        match reader.read_event().map_err(|e| xml_error(part, e))? {
            Event::Start(e) | Event::Empty(e) => {
                if e.local_name().as_ref() == "r" {
                    records += 1;
                    at = 0;
                    if records.saturating_mul(columns.len()) > MAX_VALUES {
                        return Err(xml_error(part, "too many records"));
                    }
                    continue;
                }
                let Some(column) = columns.get_mut(at).filter(|_| records > 0) else {
                    continue;
                };
                let item = if e.local_name().as_ref() == "x" {
                    let attrs = xml::attrs(&e, part)?;
                    let v = xml::get(&attrs, "v").and_then(|v| v.parse::<usize>().ok());
                    let item = v.and_then(|v| column.shared.get(v).copied());
                    item.unwrap_or_else(|| column.item(CellValue::Empty))
                } else {
                    match read_value(&e, date1904, part)? {
                        Some(v) => column.item(v),
                        None => continue,
                    }
                };
                column.index.push(item);
                at += 1;
            }
            // A record that ends early, or a value too many.
            Event::End(e) if e.local_name().as_ref() == "r" => {
                for c in columns.iter_mut() {
                    if c.index.len() < records {
                        let blank = c.item(CellValue::Empty);
                        c.index.resize(records, blank);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    for c in columns.iter_mut() {
        if c.index.len() < records {
            let blank = c.item(CellValue::Empty);
            c.index.resize(records, blank);
        }
        c.index.truncate(records);
    }
    Ok(records)
}

/// Whether numbers with this format are dates.
fn is_date_format(code: &str) -> bool {
    let mut chars = code.chars();
    let mut inside = None;
    while let Some(c) = chars.next() {
        match (inside, c) {
            (Some(end), c) if c == end => inside = None,
            (Some(_), _) => {}
            (None, '"') => inside = Some('"'),
            (None, '[') => inside = Some(']'),
            (None, '\\' | '_' | '*') => {
                chars.next();
            }
            (None, 'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S') => return true,
            _ => {}
        }
    }
    false
}

/// A value as an element, `<n v="5"/>`.
fn value_xml(v: &CellValue, dates: bool, date1904: bool, out: &mut String) {
    let (kind, text) = match v {
        CellValue::Empty => return out.push_str("<m/>"),
        CellValue::Number(n) => match iso(*n, date1904).filter(|_| dates) {
            Some(day) => ('d', day),
            None => ('n', xml::number(*n)),
        },
        CellValue::Text(t) => ('s', escape_attr(&xml::encode_xstring(t))),
        CellValue::Bool(b) => ('b', u8::from(*b).to_string()),
        CellValue::Error(e) => ('e', escape_attr(e)),
    };
    out.push('<');
    out.push(kind);
    out.push_str(" v=\"");
    out.push_str(&text);
    out.push_str("\"/>");
}

/// What Excel wants to know about the values of a field in advance.
fn describe(column: &CacheColumn, dates: bool, date1904: bool) -> String {
    let (mut blank, mut text, mut whole) = (false, false, true);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut long = false;
    for v in &column.items {
        match v {
            CellValue::Empty => blank = true,
            CellValue::Number(n) => {
                min = min.min(*n);
                max = max.max(*n);
                whole &= n.fract() == 0.0;
            }
            CellValue::Text(t) => {
                text = true;
                long |= t.encode_utf16().count() > 255;
            }
            CellValue::Bool(_) | CellValue::Error(_) => text = true,
        }
    }
    let numbers = min <= max;
    let mut out = String::new();
    let mut set = |name: &str, value: &str| out += &format!(" {name}=\"{value}\"");
    if !text && !blank && numbers {
        set("containsSemiMixedTypes", "0");
    }
    if dates && numbers {
        if !text {
            set("containsNonDate", "0");
        }
        set("containsDate", "1");
    }
    if !text && (numbers || blank) {
        set("containsString", "0");
    }
    if blank {
        set("containsBlank", "1");
    }
    if text && numbers {
        set("containsMixedTypes", "1");
    }
    if numbers && dates {
        let day = |n: f64| iso(n, date1904).unwrap_or_default();
        set("minDate", &day(min));
        // Excel gives the day after for the last one.
        set("maxDate", &day(max.floor() + 1.0));
    } else if numbers {
        set("containsNumber", "1");
        if whole {
            set("containsInteger", "1");
        }
        set("minValue", &xml::number(min));
        set("maxValue", &xml::number(max));
    }
    if long {
        set("longText", "1");
    }
    out
}

/// Whether a column goes into the file as dates.
fn as_dates(column: &CacheColumn, date1904: bool) -> bool {
    let day = |v: &CellValue| match v {
        CellValue::Number(n) => iso(*n, date1904).is_some() && *n >= 0.0,
        _ => true,
    };
    is_date_format(&column.format) && column.items.iter().all(day)
}

/// The parts for the records of `pivot`: the definition and the records.
/// `listed` tells which fields need their values listed; `old` is the text
/// of the definition so far.
pub(crate) fn write(
    pivot: &Pivot,
    listed: &[bool],
    old: Option<&str>,
    link: &str,
    format_id: &mut dyn FnMut(&str) -> u32,
    date1904: bool,
    part: &str,
) -> Result<(String, String), Error> {
    let cache = &*pivot.cache;
    let dates: Vec<bool> = cache
        .columns
        .iter()
        .map(|c| as_dates(c, date1904))
        .collect();
    let mut fields = String::new();
    for (i, f) in pivot.fields.iter().enumerate() {
        let name = escape_attr(&xml::encode_xstring(&f.name));
        let mut inner = String::new();
        let mut format = 0;
        if let Some(c) = cache.columns.get(i) {
            format = format_id(&c.format);
            let about = describe(c, dates[i], date1904);
            if listed.get(i) == Some(&true) {
                inner = format!("<sharedItems{about} count=\"{}\">", c.items.len());
                for v in &c.items {
                    value_xml(v, dates[i], date1904, &mut inner);
                }
                inner += "</sharedItems>";
            } else {
                inner = format!("<sharedItems{about}/>");
            }
        }
        let above = pivot.fields.iter().rposition(|o| o.base == Some(i));
        let above = above.map_or(String::new(), |p| format!(" par=\"{p}\""));
        if f.group != PivotGroup::None {
            let base = f.base.unwrap_or(i);
            inner += &format!("<fieldGroup{above} base=\"{base}\">");
            inner += &group_xml(pivot, i, base, date1904);
            inner += "</fieldGroup>";
        } else if !above.is_empty() {
            inner += &format!("<fieldGroup{above}/>");
        }
        let extra = if i < cache.columns.len() {
            ""
        } else {
            " databaseField=\"0\""
        };
        fields += &format!(
            "<cacheField name=\"{name}\" numFmtId=\"{format}\"{extra}>{inner}</cacheField>"
        );
    }
    let mut source = String::new();
    for (name, value) in source_attrs(&pivot.source) {
        if let Some(v) = value {
            source += &format!(" {name}=\"{}\"", escape_attr(&v));
        }
    }
    let bare = "<pivotCacheDefinition refreshedBy=\"\" refreshedDate=\"0\" createdVersion=\"6\" refreshedVersion=\"8\" minRefreshableVersion=\"3\"/>";
    let root = old
        .map(|t| Ok::<_, Error>((t, xml::root(t, part)?)))
        .transpose()?;
    let tag = root.as_ref().map_or(bare, |(t, root)| root.tag(t));
    let count = cache.records.to_string();
    // The names are written without a prefix, whatever the old text had.
    let (_, attrs) = tag.split_once(char::is_whitespace).unwrap_or(("", "/>"));
    let tag = xml::set_attrs(
        &format!("<pivotCacheDefinition {attrs}"),
        &[
            ("xmlns", Some(MAIN_NS)),
            ("xmlns:r", Some(crate::workbook::RELS_NS)),
            ("r:id", Some(link)),
            ("recordCount", Some(&count)),
            ("invalid", None),
            ("saveData", None),
            ("refreshOnLoad", None),
        ],
        part,
    )?;
    let mut rest = String::new();
    if let Some((text, root)) = &root {
        for n in xml::children(text, root, part)? {
            if n.local == "extLst" && n.prefix.is_empty() {
                rest += &text[n.range()];
            }
        }
    }
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
    let definition = format!(
        "{HEAD}{}<cacheSource type=\"worksheet\"><worksheetSource{source}/></cacheSource><cacheFields count=\"{}\">{fields}</cacheFields>{rest}</pivotCacheDefinition>",
        xml::open_tag(&tag),
        pivot.fields.len()
    );

    let mut records = format!("{HEAD}<pivotCacheRecords xmlns=\"{MAIN_NS}\" count=\"{count}\">");
    // Every value is spelled once.
    let spelled: Vec<Vec<String>> = cache
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let spell = |(n, v): (usize, &CellValue)| {
                let mut out = String::new();
                match listed.get(i) {
                    Some(true) => out = format!("<x v=\"{n}\"/>"),
                    _ => value_xml(v, dates[i], date1904, &mut out),
                }
                out
            };
            c.items.iter().enumerate().map(spell).collect()
        })
        .collect();
    for r in 0..cache.records {
        records += "<r>";
        for (c, spelled) in cache.columns.iter().zip(&spelled) {
            records += c
                .index
                .get(r)
                .and_then(|i| spelled.get(*i as usize))
                .map_or("<m/>", |s| s);
        }
        records += "</r>";
    }
    records += "</pivotCacheRecords>";
    Ok((definition, records))
}

fn group_xml(pivot: &Pivot, field: usize, base: usize, date1904: bool) -> String {
    let numbers = pivot
        .cache
        .columns
        .get(base)
        .into_iter()
        .flat_map(|c| &c.items);
    let numbers = numbers.filter_map(|v| match v {
        CellValue::Number(n) => Some(*n),
        _ => None,
    });
    let min = numbers.clone().fold(f64::INFINITY, f64::min);
    let max = numbers.fold(f64::NEG_INFINITY, f64::max);
    let (min, max) = if min <= max { (min, max) } else { (0.0, 0.0) };
    let unit = match pivot.fields[field].group {
        PivotGroup::Days => "days",
        PivotGroup::Months => "months",
        PivotGroup::Quarters => "quarters",
        PivotGroup::Years | PivotGroup::None => "years",
        PivotGroup::Steps { .. } => "",
    };
    let mut out = String::from("<rangePr");
    if let PivotGroup::Steps { start, end, step } = pivot.fields[field].group {
        if start.is_some() {
            out += " autoStart=\"0\"";
        }
        if end.is_some() {
            out += " autoEnd=\"0\"";
        }
        let (start, end) = (start.unwrap_or(min), end.unwrap_or(max));
        for (name, n) in [
            ("startNum", start),
            ("endNum", end),
            ("groupInterval", step),
        ] {
            out += &format!(" {name}=\"{}\"", xml::number(n));
        }
    } else {
        let day = |n: f64| iso(n.floor(), date1904).unwrap_or_default();
        let (start, end) = (day(min), day(max + 1.0));
        out += &format!(" groupBy=\"{unit}\" startDate=\"{start}\" endDate=\"{end}\"");
    }
    let groups = pivot.groups(field, date1904);
    out += &format!("/><groupItems count=\"{}\">", groups.len());
    for (_, name) in &groups {
        out += &format!("<s v=\"{}\"/>", escape_attr(name));
    }
    out + "</groupItems>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_text() {
        for (n, text) in [
            (45_356.0, "2024-03-05T00:00:00"),
            (45_356.75, "2024-03-05T18:00:00"),
            (1.0, "1900-01-01T00:00:00"),
        ] {
            assert_eq!(iso(n, false).unwrap(), text);
            assert_eq!(serial(text, false), Some(n));
        }
        for bad in ["", "2024", "2024-13-01", "x-y-z", "2024-03-05Tx"] {
            assert_eq!(serial(bad, false), None, "{bad}");
        }
    }

    #[test]
    fn formats_of_dates() {
        for code in ["yyyy-mm-dd", "m/d/yy h:mm", "[$-409]mmm", "hh:mm"] {
            assert!(is_date_format(code), "{code}");
        }
        for code in [
            "",
            "General",
            "0.00",
            "\"day\" 0",
            "[Red]0",
            "0\\d",
            "#,##0_m",
        ] {
            assert!(!is_date_format(code), "{code}");
        }
    }
}
