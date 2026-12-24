//! Charts on a sheet: reading them with the values the cells have now, and
//! making one from selected cells. A chart is read again only when a cell it
//! uses changes.

use std::collections::HashMap;
use std::sync::Arc;

use ed_chart::{
    Cell as Point, Chart, Column, Data, Kind as ChartType, Look, Series as Drawn, Stacking, Table,
    TextSource,
};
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

impl From<ChartKind> for ChartType {
    fn from(kind: ChartKind) -> Self {
        match kind {
            ChartKind::Column => ChartType::Column(Stacking::Beside),
            ChartKind::Bar => ChartType::Bar(Stacking::Beside),
            ChartKind::Line => ChartType::Line(Stacking::Beside),
            ChartKind::Pie => ChartType::Pie,
            ChartKind::Scatter => ChartType::Scatter,
        }
    }
}

/// What a new chart on a sheet looks like, as in Excel.
pub(crate) const LOOK: Look = Look {
    text_size: 9.0,
    framed: true,
};

/// Larger ranges are not stored a second time in the chart: Excel and this
/// program take them from the cells.
const MAX_STORED: usize = 2_000;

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
        let used = self.fill_chart(sheet, &mut chart, hidden);
        (Some(chart), used)
    }

    /// Puts what the cells hold now into a chart, and says which it uses.
    fn fill_chart(&self, sheet: usize, chart: &mut Chart, hidden: bool) -> Vec<Area> {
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
                for d in data_of(s).filter(|d| d.formula.as_ref() == Some(&r.formula)) {
                    d.format = format.clone();
                }
            }
            used.extend(areas);
        }
        used
    }

    /// The cells a chart's formula names: one or more ranges, or a name.
    pub(crate) fn chart_areas(&self, sheet: usize, formula: &str) -> Option<Vec<Area>> {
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

    /// The number format of the first cell.
    fn chart_format(&self, a: &Area) -> Option<String> {
        // As in Excel the first cell says it, even if it is empty.
        let (at, c) = self.cells_in(a.sheet as usize, area_rect(a)).next()?;
        let code = &self.style(c.style).number_format;
        let first = (at.row, at.col) == (a.first_row, a.first_col);
        (first && kind(code) != Kind::General).then(|| code.clone())
    }

    /// Adds a chart of the cells in `r` and gives its place among the
    /// drawings. A single cell stands for the table around it.
    pub fn add_chart(
        &mut self,
        sheet: usize,
        r: Rect,
        kind: impl Into<ChartType>,
        anchor: Anchor,
    ) -> Result<usize, String> {
        self.add_chart_of(sheet, (sheet, r), kind, None, anchor)
    }

    /// The same with a title, or an empty one for none, of cells that may be
    /// on another sheet.
    pub fn add_chart_of(
        &mut self,
        sheet: usize,
        (from, r): (usize, Rect),
        kind: impl Into<ChartType>,
        title: Option<&str>,
        anchor: Anchor,
    ) -> Result<usize, String> {
        let mut chart = self.chart_from(from, r, kind.into(), &LOOK)?;
        if let Some(title) = title {
            crate::chart_edit::set_title(&mut chart, title);
        }
        let part = chart_part(chart);
        let mut list = self.drawings(sheet).to_vec();
        let taken = |n: &String| list.iter().any(|d| d.name == *n);
        let name = (1..)
            .map(|i| format!("Chart {i}"))
            .find(|n| !taken(n))
            .unwrap_or_default();
        list.push(SheetDrawing::new(name, anchor, DrawingKind::Chart(part)));
        let index = list.len() - 1;
        let done = self.set_part("Insert chart", sheet, SheetPart::Drawings(list));
        done.map_err(|e| e.to_string())?;
        Ok(index)
    }

    /// The chart that [`Book::add_chart`] adds, with its values.
    pub fn chart_from(
        &self,
        sheet: usize,
        r: Rect,
        kind: ChartType,
        look: &Look,
    ) -> Result<Chart, String> {
        self.chart_from_as(sheet, r, kind, look, None)
    }

    /// The same with the series in rows, or in columns, when `by_rows` says.
    pub(crate) fn chart_from_as(
        &self,
        sheet: usize,
        r: Rect,
        kind: ChartType,
        look: &Look,
        by_rows: Option<bool>,
    ) -> Result<Chart, String> {
        let series = self.chart_series(sheet, r, kind, by_rows)?;
        let Some(s) = self.sheet(sheet) else {
            return Err("There is no such sheet".into());
        };
        let data = |r: Rect, levels: u32| Data {
            formula: Some(sheet_area(&s.name, r)),
            levels: levels as usize,
            ..Data::default()
        };
        let name = |r: Rect| TextSource {
            formula: Some(sheet_area(&s.name, r)),
            text: String::new(),
        };
        let table = Table {
            labels: series.first().and_then(|s| s.labels).map(|l| Column {
                name: None,
                data: data(l, l.rows().min(l.cols())),
            }),
            columns: series
                .iter()
                .map(|s| Column {
                    name: s.name.map(name),
                    data: data(s.values, 1),
                })
                .collect(),
        };
        let mut chart = kind.chart(&table, look);
        self.fill_chart(sheet, &mut chart, false);
        Ok(chart)
    }

    /// The kinds that suit the cells in `r`, the best one first: three to
    /// five of them.
    pub fn recommended_charts(&self, sheet: usize, r: Rect) -> Result<Vec<ChartType>, String> {
        use ChartType as K;
        use Stacking::{Beside, Stacked};
        let chart = self.chart_from(sheet, r, K::Column(Beside), &LOOK)?;
        let series: Vec<&Drawn> = chart.plots.iter().flat_map(|p| &p.series).collect();
        let labels = series.first().and_then(|s| s.categories.as_ref());
        let points = series.iter().map(|s| s.values.cells.len()).max();
        let points = points.unwrap_or(0);
        let names: Vec<&str> = labels
            .iter()
            .flat_map(|d| &d.cells)
            .filter_map(|c| match c {
                Point::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let size = |s: &Drawn| {
            let all = (0..s.values.cells.len()).filter_map(|i| s.values.number(i));
            all.map(f64::abs).fold(0.0, f64::max)
        };
        let below_zero = |s: &&Drawn| {
            let mut all = (0..s.values.cells.len()).filter_map(|i| s.values.number(i));
            all.any(|v| v < 0.0)
        };
        let below_zero = series.iter().any(below_zero);
        let sizes: Vec<f64> = series.iter().map(|s| size(s)).collect();
        let largest = sizes.iter().copied().fold(0.0, f64::max);
        let smallest = sizes.iter().copied().fold(f64::INFINITY, f64::min);
        let many = series.len() > 1;
        let over_time = labels.is_some_and(|d| {
            let date = d.format.as_deref().is_some_and(is_date_format);
            date || !d.cells.is_empty() && names.is_empty()
        });
        let long = names.iter().any(|n| n.chars().count() > 14) || points > 8;
        let mut out = Vec::new();
        if labels.is_none() && many {
            out.extend([K::Scatter, K::ScatterSmoothMarkers]);
        }
        if many && smallest > 0.0 && largest / smallest > 20.0 {
            out.push(K::ColumnLineSecond);
        }
        if over_time || points > 20 {
            out.push(K::Line(Beside));
            if !below_zero {
                out.push(match many {
                    true => K::Area(Stacked),
                    false => K::Area(Beside),
                });
            }
            out.push(K::Column(Beside));
        } else if long {
            out.extend([K::Bar(Beside), K::Column(Beside)]);
        } else {
            out.extend([K::Column(Beside), K::Bar(Beside)]);
        }
        if !many && !below_zero && (2..=7).contains(&points) {
            out.insert(1, K::Pie);
            out.push(K::Doughnut);
        }
        if many && !below_zero {
            out.push(K::Column(Stacked));
        }
        if !over_time && points > 2 {
            out.push(K::LineMarkers(Beside));
        }
        out.truncate(5);
        Ok(out)
    }

    /// The cells around all that a chart uses, when they are on one sheet.
    pub(crate) fn chart_cells_used(&self, sheet: usize, index: usize) -> Option<(usize, Rect)> {
        self.chart(sheet, index)?;
        let read = self.charts.borrow();
        let areas = &read.0.get(&(sheet, index))?.areas;
        let first = areas.first()?;
        if areas.iter().any(|a| a.sheet != first.sheet) {
            return None;
        }
        let all = areas.iter().map(area_rect).reduce(|a, b| Rect {
            top: a.top.min(b.top),
            left: a.left.min(b.left),
            bottom: a.bottom.max(b.bottom),
            right: a.right.max(b.right),
        });
        Some((first.sheet as usize, all?))
    }

    /// Makes a chart what `chart` says, as one undo step. What is the same
    /// stays as the file has it.
    pub fn change_chart(
        &mut self,
        sheet: usize,
        index: usize,
        label: &str,
        chart: Chart,
    ) -> Result<(), String> {
        let unread = || "This chart cannot be read".to_owned();
        let mut list = self.drawings(sheet).to_vec();
        let Some(DrawingKind::Chart(part)) = list.get_mut(index).map(|d| &mut d.kind) else {
            return Err(unread());
        };
        let old = with_refs(&part.xml, &part.refs);
        let xml = ed_chart::update(old.as_bytes(), &slim(chart)).map_err(|_| unread())?;
        *part = ChartPart {
            refs: refs_in(&xml),
            xml: xml.into(),
        };
        let done = self.set_drawings(label, sheet, list);
        done.map_err(|e| e.to_string())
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
    fn chart_series(
        &self,
        sheet: usize,
        r: Rect,
        kind: ChartType,
        by_rows: Option<bool>,
    ) -> Result<Vec<Series>, String> {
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
        let xy = kind.wants_numbers() && left == r.left && r.cols() > 1;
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
        let columns = by_rows.map_or(height > width || xy, |rows| !rows);
        let series = match columns {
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
        Ok(series)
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

fn is_date_format(code: &str) -> bool {
    matches!(kind(code), Kind::Date { .. })
}

/// Everything a series takes from cells but its name.
fn data_of(s: &mut Drawn) -> impl Iterator<Item = &mut Data> {
    let own = s.categories.iter_mut().chain([&mut s.values]);
    own.chain(&mut s.sizes)
}

/// The chart without the values of large ranges; one stays to say of what
/// kind they are.
fn slim(mut chart: Chart) -> Chart {
    let special = chart.is_special();
    for s in chart.plots.iter_mut().flat_map(|p| &mut p.series) {
        for d in data_of(s).filter(|d| d.formula.is_some() && d.cells.len() > MAX_STORED) {
            // The newer types take a formula without its values.
            let left = if special { 0 } else { 1 };
            d.cells.truncate(left);
            d.outer.iter_mut().for_each(Vec::clear);
        }
    }
    chart
}

/// The part of a new chart.
pub(crate) fn chart_part(chart: Chart) -> ChartPart {
    let xml = ed_chart::write(&slim(chart));
    ChartPart {
        refs: refs_in(&xml),
        xml: xml.into(),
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
fn with_refs(xml: &str, refs: &[String]) -> String {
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

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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
