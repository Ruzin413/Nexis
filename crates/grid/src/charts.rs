//! Charts on a sheet: reading them with the values the cells have now, and
//! making one from selected cells. A chart is read again only when a cell it
//! uses changes.

use std::collections::HashMap;
use std::sync::Arc;

use ed_chart::{Cell as Point, Chart};
use ed_formula::{Area, CellAddr, Expr, parse};
use ed_model::sheet::{
    Anchor, CellRef, CellValue, ChartPart, DrawingKind, SheetDrawing, SheetPart,
};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

use crate::book::{Book, BookError};
use crate::format::{Kind, format_number, general_number, kind};
use crate::nav::Rect;

/// Most series made from a selection, as in Excel.
const MAX_SERIES: u32 = 255;

struct Read {
    part: ChartPart,
    areas: Vec<Area>,
    chart: Option<Arc<Chart>>,
}

/// The charts drawn so far, by sheet and place among its drawings.
#[derive(Default)]
pub(crate) struct ChartCache(HashMap<(usize, usize), Read>);

impl ChartCache {
    pub fn reset(&mut self) {
        self.0.clear();
    }

    /// Forgets the charts that use one of these cells.
    pub fn changed<'a>(&mut self, cells: impl Iterator<Item = &'a CellAddr> + Clone) {
        let used = |a: &Area, c: &CellAddr| {
            a.sheet == c.sheet
                && (a.first_row..=a.last_row).contains(&c.row)
                && (a.first_col..=a.last_col).contains(&c.col)
        };
        self.0
            .retain(|_, r| !cells.clone().any(|c| r.areas.iter().any(|a| used(a, c))));
    }
}

/// The kinds of chart that can be made from cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Pie,
    Scatter,
}

/// One series: cells for its name, its categories and its values.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Series {
    name: Option<Rect>,
    labels: Option<Rect>,
    values: Rect,
}

impl Book {
    pub fn drawings(&self, sheet: usize) -> &[SheetDrawing] {
        self.sheet(sheet).map_or(&[], |s| &s.drawings)
    }

    /// A chart with what its cells hold now, or `None` when the drawing is
    /// no chart or cannot be read.
    pub fn chart(&self, sheet: usize, index: usize) -> Option<Arc<Chart>> {
        let DrawingKind::Chart(part) = &self.drawings(sheet).get(index)?.kind else {
            return None;
        };
        if let Some(r) = self.charts.borrow().0.get(&(sheet, index))
            && Arc::ptr_eq(&r.part.xml, &part.xml)
            && r.part.refs == part.refs
        {
            return r.chart.clone();
        }
        let (chart, areas) = self.read_chart(sheet, part);
        let chart = chart.map(Arc::new);
        self.charts.borrow_mut().0.insert(
            (sheet, index),
            Read {
                part: part.clone(),
                areas,
                chart: chart.clone(),
            },
        );
        chart
    }

    fn read_chart(&self, sheet: usize, part: &ChartPart) -> (Option<Chart>, Vec<Area>) {
        let xml = with_refs(&part.xml, &part.refs);
        let Ok(mut chart) = ed_chart::read(xml.as_bytes()) else {
            return (None, Vec::new());
        };
        // Excel leaves out hidden cells unless told otherwise.
        let hidden = xml.contains("plotVisOnly val=\"0\"");
        let mut used = Vec::new();
        for r in chart.references() {
            // Cells of another workbook keep the values the file has.
            let Some(areas) = self.chart_areas(sheet, &r.formula) else {
                continue;
            };
            let mut rows = Vec::new();
            for a in &areas {
                self.chart_cells(a, hidden, &mut rows);
            }
            let format = areas.first().and_then(|a| self.chart_format(a));
            let date1904 = self.workbook().date1904;
            let text = |n: f64| match &format {
                Some(code) => format_number(n, code, date1904).text.unwrap_or_default(),
                None => general_number(n, 11).unwrap_or_default(),
            };
            chart.set_data(&r.formula, &rows, &text);
            for s in chart.plots.iter_mut().flat_map(|p| &mut p.series) {
                let data = s.categories.iter_mut().chain([&mut s.values]);
                for d in data.filter(|d| d.formula.as_ref() == Some(&r.formula)) {
                    d.format = format.clone();
                }
            }
            used.extend(areas);
        }
        (Some(chart), used)
    }

    /// The cells a chart's formula names: one or more ranges, or a name.
    fn chart_areas(&self, sheet: usize, formula: &str) -> Option<Vec<Area>> {
        let sheet = sheet as u32;
        let inner = formula.trim().strip_prefix('(');
        let inner = inner.and_then(|f| f.strip_suffix(')'));
        let mut out = Vec::new();
        for part in split_list(inner.unwrap_or(formula)) {
            let e = parse(part).ok()?;
            let named = match &e {
                Expr::Name(n) => self.name_anywhere(sheet, n),
                _ => None,
            };
            let Expr::Ref(r) = named.as_ref().unwrap_or(&e) else {
                return None;
            };
            let mut a = r.area(sheet, &|n| self.sheet_named(n))?;
            let (rows, cols) = self.extent(a.sheet as usize);
            if a.last_row >= MAX_ROWS - 1 {
                a.last_row = rows.saturating_sub(1).max(a.first_row);
            }
            if a.last_col >= MAX_COLS - 1 {
                a.last_col = cols.saturating_sub(1).max(a.first_col);
            }
            out.push(a);
        }
        Some(out)
    }

    /// A defined name, with its sheet in front of it or not.
    fn name_anywhere(&self, sheet: u32, name: &str) -> Option<Expr> {
        let (sheet, name) = match name.rsplit_once('!') {
            Some((s, n)) => (self.sheet_named(s.trim_matches('\'')), n),
            None => (Some(sheet), name),
        };
        let own = sheet.and_then(|s| self.name(Some(s), name));
        own.or_else(|| self.name(None, name)).cloned()
    }

    fn chart_cells(&self, a: &Area, hidden: bool, rows: &mut Vec<Vec<Point>>) {
        let sheet = a.sheet as usize;
        let Some(s) = self.sheet(sheet) else { return };
        for row in a.first_row..=a.last_row {
            if !hidden && s.hidden_rows.contains(row) {
                continue;
            }
            let cols = a.first_col..=a.last_col;
            let cols = cols.filter(|c| hidden || !s.hidden_cols.contains(*c));
            let point = |col| match &*self.value_at(sheet, CellRef { row, col }) {
                CellValue::Number(n) => Point::Number(*n),
                CellValue::Text(t) => Point::Text(t.clone()),
                CellValue::Bool(b) => Point::Number(f64::from(*b)),
                CellValue::Empty | CellValue::Error(_) => Point::Empty,
            };
            rows.push(cols.map(point).collect());
        }
    }

    /// The number format of the first cells with one.
    fn chart_format(&self, a: &Area) -> Option<String> {
        let cells = self.cells_in(a.sheet as usize, area_rect(a)).take(8);
        cells
            .map(|(_, c)| &self.style(c.style).number_format)
            .find(|code| kind(code) != Kind::General)
            .cloned()
    }

    /// Adds a chart of the cells in `r` and gives its place among the
    /// drawings. A single cell stands for the table around it.
    pub fn add_chart(
        &mut self,
        sheet: usize,
        r: Rect,
        kind: ChartKind,
        anchor: Anchor,
    ) -> Result<usize, String> {
        let series = self.chart_series(sheet, r, kind)?;
        let Some(s) = self.sheet(sheet) else {
            return Err("There is no such sheet".into());
        };
        let refs = |r: Rect| sheet_area(&s.name, r);
        let numbers = |r: &Rect| {
            let values = self.cells_in(sheet, *r).map(|(_, c)| &c.value);
            let mut values = values.filter(|v| **v != CellValue::Empty);
            values.all(|v| matches!(v, CellValue::Number(_)))
        };
        let numbers = series
            .first()
            .and_then(|s| s.labels)
            .is_some_and(|l| numbers(&l));
        let label_kind = |l: &Rect| match l.rows().min(l.cols()) {
            1 if numbers => Labels::Numbers,
            1 => Labels::Texts,
            _ => Labels::Levels,
        };
        let parts = series.into_iter().map(|one| Parts {
            name: one.name.map(refs),
            labels: one.labels.map(|l| (refs(l), label_kind(&l))),
            values: refs(one.values),
        });
        let part = new_chart(kind, &parts.collect::<Vec<_>>());
        let taken = |n: &String| s.drawings.iter().any(|d| d.name == *n);
        let name = (1..)
            .map(|i| format!("Chart {i}"))
            .find(|n| !taken(n))
            .unwrap_or_default();
        let mut list = s.drawings.clone();
        list.push(SheetDrawing {
            name,
            anchor,
            kind: DrawingKind::Chart(part),
            source: None,
        });
        let index = list.len() - 1;
        let done = self.set_part("Insert chart", sheet, SheetPart::Drawings(list));
        done.map_err(|e| e.to_string())?;
        Ok(index)
    }

    pub fn set_drawings(
        &mut self,
        label: &str,
        sheet: usize,
        list: Vec<SheetDrawing>,
    ) -> Result<(), BookError> {
        self.set_part(label, sheet, SheetPart::Drawings(list))
    }

    /// Splits a table into series the way Excel does: names in the first row
    /// and labels in the first columns if there are any, and the longer side
    /// of what is left along the axis.
    fn chart_series(&self, sheet: usize, r: Rect, kind: ChartKind) -> Result<Vec<Series>, String> {
        let r = match r.rows() == 1 && r.cols() == 1 {
            true => self.region(sheet, r.top_left()),
            false => r,
        };
        let (rows, cols) = self.extent(sheet);
        let r = Rect {
            bottom: r.bottom.min(rows.max(r.top + 1) - 1),
            right: r.right.min(cols.max(r.left + 1) - 1),
            ..r
        };
        let value = |row, col| self.value_at(sheet, CellRef { row, col });
        let is_date = |row, col| {
            let code = |c: &ed_model::sheet::Cell| self.style(c.style).number_format.clone();
            let code = self.cell(sheet, CellRef { row, col }).map(code);
            code.is_some_and(|c| matches!(self::kind(&c), Kind::Date { .. }))
        };
        // What stands for a label rather than a value.
        let label = |row, col| match &*value(row, col) {
            CellValue::Text(_) => true,
            CellValue::Number(_) => is_date(row, col),
            _ => false,
        };
        let empty = |row, col| *value(row, col) == CellValue::Empty;
        let corner = empty(r.top, r.left) && r.rows() > 1 && r.cols() > 1;
        let last = (r.bottom, r.right);
        // Judged by the last row and column, past names and labels.
        let mut left = r.left;
        while left < r.right && (label(last.0, left) || corner && left == r.left) {
            left += 1;
        }
        let mut top = r.top;
        while top < r.bottom && (label(top, last.1) || corner && top == r.top) {
            top += 1;
        }
        if left == r.left && top > r.top && r.cols() > 1 && self.years(sheet, top, r) {
            left += 1;
        }
        let xy = kind == ChartKind::Scatter && left == r.left && r.cols() > 1;
        if xy {
            left += 1;
        }
        let has_numbers = (top..=r.bottom).any(|row| {
            (left..=r.right).any(|col| matches!(&*value(row, col), CellValue::Number(_)))
        });
        if !has_numbers {
            return Err("Select cells with numbers first".into());
        }
        let (height, width) = (r.bottom - top + 1, r.right - left + 1);
        let rect = |top, left, bottom, right| Rect {
            top,
            left,
            bottom,
            right,
        };
        let names = (left > r.left).then(|| rect(top, r.left, r.bottom, left - 1));
        let heads = (top > r.top).then(|| rect(r.top, left, top - 1, r.right));
        let series: Vec<Series> = match height > width || xy {
            true => (left..=r.right)
                .take(MAX_SERIES as usize)
                .map(|col| Series {
                    name: heads.map(|h| rect(h.top, col, h.bottom, col)),
                    labels: names,
                    values: rect(top, col, r.bottom, col),
                })
                .collect(),
            false => (top..=r.bottom)
                .take(MAX_SERIES as usize)
                .map(|row| Series {
                    name: names.map(|n| rect(row, n.left, row, n.right)),
                    labels: heads,
                    values: rect(row, left, row, r.right),
                })
                .collect(),
        };
        // A pie has room for one.
        let most = if kind == ChartKind::Pie {
            1
        } else {
            series.len()
        };
        Ok(series.into_iter().take(most).collect())
    }

    /// Whether the first column holds years: Excel would plot them as values.
    fn years(&self, sheet: usize, top: u32, r: Rect) -> bool {
        (top..=r.bottom.min(top + 500)).all(|row| {
            let at = CellRef { row, col: r.left };
            matches!(&*self.value_at(sheet, at),
                CellValue::Number(n) if n.fract() == 0.0 && (1900.0..2200.0).contains(n))
        })
    }
}

fn area_rect(a: &Area) -> Rect {
    Rect {
        top: a.first_row,
        left: a.first_col,
        bottom: a.last_row,
        right: a.last_col,
    }
}

/// `Sheet1!$A$1:$B$5`
pub(crate) fn sheet_area(sheet: &str, r: Rect) -> String {
    let cell = |row: u32, col: u32| format!("${}${}", ed_formula::column_name(col), row + 1);
    let mut cells = cell(r.top, r.left);
    if (r.top, r.left) != (r.bottom, r.right) {
        cells += &format!(":{}", cell(r.bottom, r.right));
    }
    let quoted = format!("'{}'!{cells}", sheet.replace('\'', "''"));
    // Written without quotes where they are not needed.
    parse(&quoted).map_or(quoted, |e| e.to_formula())
}

/// Splits at commas that are not in a quoted sheet name.
fn split_list(text: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    text.split(move |c| {
        quoted ^= c == '\'';
        c == ',' && !quoted
    })
}

/// The chart with `refs` as the formulas in it, in their order.
pub(crate) fn with_refs(xml: &str, refs: &[String]) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut refs = refs.iter();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        let Some(end) = rest[i..].find('>').map(|e| i + e + 1) else {
            break;
        };
        let formula = is_formula(&rest[i + 1..end - 1]);
        out += &rest[..end];
        rest = &rest[end..];
        if formula
            && let Some(close) = rest.find("</")
            && let Some(new) = refs.next()
        {
            out += &escape(new);
            rest = &rest[close..];
        }
    }
    out + rest
}

/// Whether a tag, without its brackets, starts a formula.
fn is_formula(tag: &str) -> bool {
    let name = tag.split_whitespace().next().unwrap_or_default();
    (name == "f" || name.ends_with(":f")) && !name.starts_with('/')
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) const GREY_TEXT: &str = "<a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"65000\"/><a:lumOff val=\"35000\"/></a:schemeClr></a:solidFill>";
const GREY_LINE: &str = "<c:spPr><a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"15000\"/><a:lumOff val=\"85000\"/></a:schemeClr></a:solidFill></a:ln></c:spPr>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Labels {
    Numbers,
    Texts,
    /// Several columns or rows.
    Levels,
}

/// The formulas of one series.
#[derive(Clone, Debug)]
pub(crate) struct Parts {
    pub name: Option<String>,
    pub labels: Option<(String, Labels)>,
    pub values: String,
}

/// The formulas in a chart's XML, in their order.
pub(crate) fn refs_in(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        let Some(end) = rest[i..].find('>').map(|e| i + e + 1) else {
            break;
        };
        let formula = is_formula(&rest[i + 1..end - 1]);
        rest = &rest[end..];
        if formula && let Some(close) = rest.find("</") {
            out.push(unescape(&rest[..close]));
        }
    }
    out
}

/// A chart as Excel writes a new one.
pub(crate) fn new_chart(kind: ChartKind, series: &[Parts]) -> ChartPart {
    let xml = chart_xml(kind, series);
    ChartPart {
        refs: refs_in(&xml),
        xml: xml.into(),
    }
}

fn chart_xml(kind: ChartKind, series: &[Parts]) -> String {
    let mut body = String::new();
    for (i, s) in series.iter().enumerate() {
        body += &format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        if let Some(name) = &s.name {
            let name = escape(name);
            body += &format!("<c:tx><c:strRef><c:f>{name}</c:f></c:strRef></c:tx>");
        }
        let color = i % 6 + 1;
        body += &match kind {
            ChartKind::Column | ChartKind::Bar => "<c:invertIfNegative val=\"0\"/>".to_owned(),
            ChartKind::Line => format!(
                "<c:spPr><a:ln w=\"28575\" cap=\"rnd\"><a:solidFill><a:schemeClr val=\"accent{color}\"/></a:solidFill><a:round/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>"
            ),
            ChartKind::Scatter => "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/></c:marker>".to_owned(),
            ChartKind::Pie => String::new(),
        };
        let (x, y) = match kind {
            ChartKind::Scatter => ("xVal", "yVal"),
            _ => ("cat", "val"),
        };
        if let Some((labels, kind)) = &s.labels {
            let kind = match kind {
                Labels::Numbers => "numRef",
                Labels::Texts => "strRef",
                Labels::Levels => "multiLvlStrRef",
            };
            let labels = escape(labels);
            body += &format!("<c:{x}><c:{kind}><c:f>{labels}</c:f></c:{kind}></c:{x}>");
        }
        let values = escape(&s.values);
        body += &format!("<c:{y}><c:numRef><c:f>{values}</c:f></c:numRef></c:{y}>");
        body += match kind {
            ChartKind::Line | ChartKind::Scatter => "<c:smooth val=\"0\"/></c:ser>",
            _ => "</c:ser>",
        };
    }
    const AXES: &str = "<c:axId val=\"111111111\"/><c:axId val=\"222222222\"/>";
    let plot = match kind {
        ChartKind::Column | ChartKind::Bar => {
            let (dir, gap) = match kind {
                ChartKind::Bar => ("bar", 182),
                _ => ("col", 219),
            };
            format!(
                "<c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{body}<c:gapWidth val=\"{gap}\"/><c:overlap val=\"-27\"/>{AXES}</c:barChart>"
            )
        }
        ChartKind::Line => format!(
            "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{body}<c:marker val=\"1\"/>{AXES}</c:lineChart>"
        ),
        ChartKind::Pie => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{body}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
        ChartKind::Scatter => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{body}{AXES}</c:scatterChart>"
        ),
    };
    let axis = |id: &str, other: &str, pos: &str, grid: bool| {
        let grid = match grid {
            true => format!("<c:majorGridlines>{GREY_LINE}</c:majorGridlines>"),
            false => String::new(),
        };
        format!(
            "<c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{grid}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>{GREY_LINE}<c:crossAx val=\"{other}\"/><c:crosses val=\"autoZero\"/>"
        )
    };
    let (one, two) = ("111111111", "222222222");
    let (x_pos, y_pos) = match kind {
        ChartKind::Bar => ("l", "b"),
        _ => ("b", "l"),
    };
    let axes = match kind {
        ChartKind::Pie => String::new(),
        ChartKind::Scatter => format!(
            "<c:valAx>{}<c:crossBetween val=\"midCat\"/></c:valAx><c:valAx>{}<c:crossBetween val=\"midCat\"/></c:valAx>",
            axis(one, two, x_pos, true),
            axis(two, one, y_pos, true)
        ),
        _ => format!(
            "<c:catAx>{}<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx><c:valAx>{}<c:crossBetween val=\"between\"/></c:valAx>",
            axis(one, two, x_pos, false),
            axis(two, one, y_pos, true)
        ),
    };
    let one_named = matches!(series, [s] if s.name.is_some());
    let title = match one_named {
        true => format!(
            "<c:title><c:overlay val=\"0\"/><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1400\" b=\"0\">{GREY_TEXT}</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr></c:title><c:autoTitleDeleted val=\"0\"/>"
        ),
        false => "<c:autoTitleDeleted val=\"1\"/>".to_owned(),
    };
    let legend = match series.len() > 1 || kind == ChartKind::Pie {
        true => "<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>",
        false => "",
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/><c:chart>{title}<c:plotArea><c:layout/>{plot}{axes}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"900\">{GREY_TEXT}</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr></c:chartSpace>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_put_in_their_places() {
        let xml = "<c:tx><c:f>A1</c:f></c:tx><c:v>x</c:v><c:f a=\"1\">B1</c:f><c:fmt>k</c:fmt>";
        let refs = ["'a & b'!C1".to_owned(), "D1".to_owned()];
        assert_eq!(
            with_refs(xml, &refs),
            "<c:tx><c:f>'a &amp; b'!C1</c:f></c:tx><c:v>x</c:v><c:f a=\"1\">D1</c:f><c:fmt>k</c:fmt>"
        );
        assert_eq!(refs_in(&with_refs(xml, &refs)), refs);
        assert_eq!(with_refs("<c:f>A1", &refs), "<c:f>A1");
        assert_eq!(with_refs("a < b", &[]), "a < b");
    }

    #[test]
    fn lists_split_outside_quotes() {
        let parts: Vec<_> = split_list("Sheet1!$A$1,'a,b'!$B$2").collect();
        assert_eq!(parts, ["Sheet1!$A$1", "'a,b'!$B$2"]);
    }
}
