//! New charts of the cells of a sheet, written as Excel writes them.

use ed_formula::column_name;
use ed_model::sheet::{
    Anchor, CellRef, CellValue, ChartPart, Corner, DrawingKind, PageSetup, Sheet, SheetDrawing,
    SheetPart,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tools, clip, list, object, text, used_extent};
use crate::address::{Range, cell_name, parse_cell, parse_range, quote_sheet, range_name};

const MAX_CHARTS: usize = 20;
const MAX_SERIES: usize = 50;
/// Excel's size for a new chart, in EMU.
const SIZE: (i64, i64) = (4_572_000, 2_743_200);
/// A column and a row of the usual size, in EMU.
const CELL: (i64, i64) = (609_600, 190_500);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChartsArgs {
    #[serde(default)]
    charts: Vec<ChartArgs>,
    #[serde(default)]
    delete: Vec<String>,
    /// Where the charts to delete are.
    sheet: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartArgs {
    kind: Kind,
    values: Ranges,
    labels: Option<String>,
    title: Option<String>,
    x_title: Option<String>,
    y_title: Option<String>,
    place: Option<String>,
    replaces: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Ranges {
    One(String),
    Several(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Column,
    StackedColumn,
    Bar,
    StackedBar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
}

const KINDS: [&str; 9] = [
    "column",
    "stacked_column",
    "bar",
    "stacked_bar",
    "line",
    "area",
    "pie",
    "doughnut",
    "scatter",
];

/// The formulas of one series.
struct Series {
    name: Option<String>,
    labels: Option<String>,
    /// Labels that are numbers, such as years.
    numbers: bool,
    values: String,
}

fn value_at(sheet: &Sheet, at: CellRef) -> &CellValue {
    sheet.cells.get(&at).map_or(&CellValue::Empty, |c| &c.value)
}

/// A row or column of cells.
fn line(r: &Range) -> impl Iterator<Item = CellRef> + use<> {
    let r = *r;
    (r.first.row..=r.last.row)
        .flat_map(move |row| (r.first.col..=r.last.col).map(move |col| CellRef { row, col }))
}

/// Without the first cell.
fn tail(r: &Range) -> Range {
    let mut r = *r;
    if r.first.row < r.last.row {
        r.first.row += 1;
    } else {
        r.first.col += 1;
    }
    r
}

/// `Sheet1!$A$1:$A$5`
fn formula(sheet: &str, r: &Range) -> String {
    let cell = |at: CellRef| format!("${}${}", column_name(at.col), at.row + 1);
    let mut cells = cell(r.first);
    if r.first != r.last {
        cells = format!("{cells}:{}", cell(r.last));
    }
    format!("{}!{cells}", quote_sheet(sheet))
}

/// Whether the first cell of a line of values is its heading: text, or a
/// year over numbers that are none.
fn has_heading(sheet: &Sheet, r: &Range) -> bool {
    let year = |v: &CellValue| matches!(v, CellValue::Number(n) if n.fract() == 0.0 && (1900.0..2200.0).contains(n));
    let mut cells = line(r).map(|at| value_at(sheet, at));
    let first = cells.next().unwrap_or(&CellValue::Empty);
    match first {
        CellValue::Text(_) => r.cell_count() > 1,
        v if year(v) => {
            let mut rest = cells.filter(|v| **v != CellValue::Empty).peekable();
            rest.peek().is_some() && !rest.any(year)
        }
        _ => false,
    }
}

impl Tools<'_> {
    pub(super) fn insert_charts(&mut self, args: ChartsArgs) -> Result<Value, String> {
        if args.charts.len() > MAX_CHARTS {
            return Err(format!("One call makes at most {MAX_CHARTS} charts."));
        }
        if args.charts.is_empty() && args.delete.is_empty() {
            return Err("Give charts to make, or the names of charts to delete.".into());
        }
        let wb = &self.scratch;
        // The drawings of each sheet that changes.
        let mut changed: Vec<(usize, Vec<SheetDrawing>)> = Vec::new();
        let mut open = |sheet: usize| -> usize {
            if let Some(i) = changed.iter().position(|(s, _)| *s == sheet) {
                return i;
            }
            changed.push((sheet, wb.sheets[sheet].drawings.clone()));
            changed.len() - 1
        };
        let home = match &args.sheet {
            Some(_) => crate::address::sheet_arg(wb, args.sheet.as_deref(), self.default_sheet)?,
            None => self.default_sheet,
        };
        let mut lists: Vec<usize> = Vec::new();
        if !args.delete.is_empty() {
            lists.push(open(home));
        }
        let mut made = Vec::new();
        for chart in &args.charts {
            let (home, xml, about) = self.chart_xml(chart)?;
            let place = match &chart.place {
                Some(place) => Some(parse_cell(place, wb, home)?),
                None => None,
            };
            let on = place.map_or(home, |p| p.sheet);
            lists.push(open(on));
            made.push((on, place.map(|p| p.first), xml, about));
        }
        let name_error = |name: &str, all: &[SheetDrawing]| {
            let charts = all
                .iter()
                .filter(|d| matches!(d.kind, DrawingKind::Chart(_)));
            let names: Vec<&str> = charts.map(|d| d.name.as_str()).collect();
            match names.is_empty() {
                true => format!("There is no chart '{name}': this sheet has none."),
                false => format!(
                    "There is no chart '{name}'. The charts here: {}.",
                    names.join(", ")
                ),
            }
        };
        let find = |name: &str, all: &[SheetDrawing]| {
            let named = |d: &SheetDrawing| {
                matches!(d.kind, DrawingKind::Chart(_)) && d.name.eq_ignore_ascii_case(name.trim())
            };
            all.iter()
                .position(named)
                .ok_or_else(|| name_error(name, all))
        };
        let mut lists = lists.into_iter();
        if !args.delete.is_empty()
            && let Some(i) = lists.next()
        {
            let all = &mut changed[i].1;
            for name in &args.delete {
                let at = find(name, all)?;
                all.remove(at);
            }
        }
        let mut names = Vec::new();
        // Where the last chart of this call in a row ends: its sheet, row
        // and right edge.
        let mut end: Option<(usize, u32, i64)> = None;
        for ((chart, (on, place, xml, about)), i) in args.charts.iter().zip(made).zip(lists) {
            let all = &mut changed[i].1;
            let kind = DrawingKind::Chart(ChartPart {
                refs: about.refs,
                xml: xml.into(),
            });
            let mut anchor = place.map(at_cell);
            let mut name = None;
            if let Some(old) = &chart.replaces {
                let at = find(old, all)?;
                let old = all.remove(at);
                anchor = anchor.or(Some(old.anchor));
                name = Some(old.name);
            }
            let free = |n: &String| !all.iter().any(|d| d.name.eq_ignore_ascii_case(n));
            let name = name.unwrap_or_else(|| {
                let mut names = (1..).map(|i| format!("Chart {i}"));
                names.find(free).unwrap_or_default()
            });
            let mut anchor = anchor.unwrap_or_else(|| at_cell(free_cell(&wb.sheets[on], all)));
            // Charts that are to stand beside each other do, with neither a
            // hole between them nor one over the other.
            if let Anchor::Cell { from, width, .. } = &mut anchor {
                let row = from.cell.row;
                let beside = end.filter(|(sheet, r, right)| {
                    (*sheet, *r) == (on, row) && left_of(&wb.sheets[on], from) > right - SIZE.0
                });
                if let Some((.., right)) = beside.filter(|_| chart.replaces.is_none()) {
                    *from = corner_at(&wb.sheets[on], right + GAP);
                    from.cell.row = row;
                }
                end = Some((on, row, left_of(&wb.sheets[on], from) + *width));
            }
            let stands = match anchor {
                Anchor::Cells { from, .. } | Anchor::Cell { from, .. } => cell_name(from.cell),
                Anchor::Sheet { .. } => String::new(),
            };
            names.push(json!({"name": name, "sheet": wb.sheets[on].name, "place": stands, "series": about.series}));
            all.push(SheetDrawing::new(name, anchor, kind));
        }
        let ops: Vec<_> = changed
            .into_iter()
            .flat_map(|(sheet, list)| {
                let page = self.page_for(sheet, &list);
                let parts = std::iter::once(SheetPart::Drawings(list)).chain(page);
                self.changed_parts(sheet, parts)
            })
            .collect();
        let several = |n: usize, one: &str| match n {
            1 => format!("a {one}"),
            n => format!("{n} {one}s"),
        };
        let mut what = Vec::new();
        let new = args.charts.iter().filter(|c| c.replaces.is_none()).count();
        if let [chart] = args.charts.as_slice() {
            let kind = KINDS[chart.kind as usize].replace('_', " ");
            let verb = if new == 1 { "Insert" } else { "Change" };
            let title = chart
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty());
            let title = title.map_or(String::new(), |t| {
                format!(" \u{201c}{}\u{201d}", crate::rewrite::short(t, 40))
            });
            what.push(format!("{verb} a {kind} chart{title}"));
        } else {
            if new > 0 {
                what.push(format!("Insert {}", several(new, "chart")));
            }
            if args.charts.len() > new {
                what.push(format!(
                    "Change {}",
                    several(args.charts.len() - new, "chart")
                ));
            }
        }
        if !args.delete.is_empty() {
            what.push(format!("Delete {}", several(args.delete.len(), "chart")));
        }
        let label = what.join("; ");
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(id, &label, json!({ "charts": names })))
    }

    /// A sheet that is all new is printed one page wide; the user's own is
    /// left as it is.
    fn page_for(&self, sheet: usize, charts: &[SheetDrawing]) -> Option<SheetPart> {
        let s = self.scratch.sheets.get(sheet)?;
        let own = s.cells.keys().any(|at| !self.marks.cell(sheet, *at));
        if own || s.page != PageSetup::default() {
            return None;
        }
        let right = |d: &SheetDrawing| match d.anchor {
            Anchor::Cell { from, width, .. } => left_of(s, &from) + width,
            _ => 0,
        };
        let mut page = PageSetup::default();
        // More than an upright page is wide, about 17 cm.
        page.landscape = charts.iter().map(right).max().unwrap_or(0) > 6_200_000;
        (page.fit.on, page.fit.wide, page.fit.tall) = (true, 1, 0);
        Some(SheetPart::PageSetup(Box::new(page)))
    }

    /// The sheet of the data, the chart and what is in it.
    fn chart_xml(&self, args: &ChartArgs) -> Result<(usize, String, About), String> {
        let wb = &self.scratch;
        let filled = |text: &str| {
            let range = parse_range(text, wb, self.default_sheet)?;
            used_extent(&wb.sheets[range.sheet])
                .and_then(|extent| clip(&range, extent))
                .ok_or_else(|| format!("{} is empty.", range_name(wb, &range)))
        };
        let mut labels = args.labels.as_deref().map(filled).transpose()?;
        if let Some(l) = &labels
            && l.rows() > 1
            && l.cols() > 1
        {
            return Err(format!(
                "labels must be one column or one row, but {} is {} by {}.",
                range_name(wb, l),
                l.rows(),
                l.cols()
            ));
        }
        let given = match &args.values {
            Ranges::One(one) => vec![filled(one)?],
            Ranges::Several(all) => all.iter().map(|v| filled(v)).collect::<Result<_, _>>()?,
        };
        let Some(home) = given.first().map(|r| r.sheet) else {
            return Err(
                "values is empty. Give the cells with the numbers, such as [\"C1:C13\"].".into(),
            );
        };
        let mut lines: Vec<Range> = Vec::new();
        for r in &given {
            let down = match &labels {
                Some(l) if l.cell_count() > 1 => l.rows() > 1,
                _ => r.rows() >= r.cols(),
            };
            let count = if down { r.cols() } else { r.rows() };
            if lines.len() as u64 + count > MAX_SERIES as u64 {
                return Err(format!("A chart takes at most {MAX_SERIES} series."));
            }
            for i in 0..count as u32 {
                let mut one = *r;
                if down {
                    one.first.col += i;
                    one.last.col = one.first.col;
                } else {
                    one.first.row += i;
                    one.last.row = one.first.row;
                }
                lines.push(one);
            }
        }
        let sheet = |r: &Range| &wb.sheets[r.sheet];
        let long = labels.as_ref().map(Range::cell_count);
        let headed = long.is_some_and(|n| lines.iter().all(|r| r.cell_count() == n + 1))
            || lines.iter().any(|r| has_heading(sheet(r), r));
        let headed = headed && lines.iter().all(|r| r.cell_count() > 1);
        let size = lines[0].cell_count() - u64::from(headed);
        if let Some(l) = &mut labels
            && l.cell_count() == size + 1
        {
            *l = tail(l);
        }
        let wrong = lines
            .iter()
            .find(|r| r.cell_count() != lines[0].cell_count());
        if let Some(r) = wrong {
            return Err(format!(
                "All series must be as long as the first, but {} is not as long as {}.",
                range_name(wb, r),
                range_name(wb, &lines[0])
            ));
        }
        if let Some(l) = &labels
            && l.cell_count() != size
        {
            return Err(format!(
                "labels and values must cover the same rows or columns, but {} has {} cells and {} has {}.",
                range_name(wb, l),
                l.cell_count(),
                range_name(wb, &lines[0]),
                lines[0].cell_count()
            ));
        }
        if matches!(args.kind, Kind::Pie) && lines.len() > 1 {
            return Err(
                "A pie shows one series. Give one column or row of values, or take another kind."
                    .into(),
            );
        }
        if args.kind == Kind::Scatter && labels.is_none() {
            return Err("A scatter chart needs labels: the cells with the x values.".into());
        }
        let numbers = |r: &Range| {
            let mut filled = line(r)
                .map(|at| value_at(sheet(r), at))
                .filter(|v| **v != CellValue::Empty)
                .peekable();
            filled.peek().is_some() && filled.all(|v| matches!(v, CellValue::Number(_)))
        };
        let label_numbers = labels.as_ref().is_some_and(numbers);
        if args.kind == Kind::Scatter && !label_numbers {
            return Err("The labels of a scatter chart are its x values and must be numbers. For names take column, bar or line.".into());
        }
        let label = labels.as_ref().map(|l| formula(&sheet(l).name, l));
        let mut series = Vec::new();
        let mut shown = Vec::new();
        for r in &lines {
            let values = if headed { tail(r) } else { *r };
            let is_number = |at| matches!(value_at(sheet(r), at), CellValue::Number(_));
            if !line(&values).any(is_number) {
                return Err(format!(
                    "{} holds no numbers. values are the cells with numbers; names of items go into labels.",
                    range_name(wb, &values)
                ));
            }
            let head = Range {
                last: r.first,
                ..*r
            };
            shown.push(match value_at(sheet(r), r.first) {
                CellValue::Text(t) if headed => json!(crate::rewrite::short(t, 60)),
                _ => json!(range_name(wb, &values)),
            });
            series.push(Series {
                name: headed.then(|| formula(&sheet(r).name, &head)),
                labels: label.clone(),
                numbers: label_numbers,
                values: formula(&sheet(r).name, &values),
            });
        }
        let refs = series
            .iter()
            .flat_map(|s| [s.name.clone(), s.labels.clone(), Some(s.values.clone())])
            .flatten()
            .collect();
        let titles = [&args.title, &args.x_title, &args.y_title];
        let titles = titles.map(|t| t.as_deref().map(plain).filter(|t| !t.is_empty()));
        let xml = write(args.kind, &series, titles);
        let about = About {
            refs,
            series: shown,
        };
        Ok((home, xml, about))
    }
}

struct About {
    refs: Vec<String>,
    series: Vec<Value>,
}

/// Between charts beside each other, in EMU.
const GAP: i64 = 120_000;

/// The width of a column in EMU: seven pixels for a character and five more.
fn width_of(s: &Sheet, col: u32) -> i64 {
    match s.col_widths.get(&col) {
        _ if s.hidden_cols.contains(col) => 0,
        Some(chars) => ((chars * 7.0).round() as i64 + 5) * 9_525,
        None => CELL.0,
    }
}

/// How far a place is from the left edge of the sheet.
fn left_of(s: &Sheet, at: &Corner) -> i64 {
    let before = (0..at.cell.col).map(|col| width_of(s, col)).sum::<i64>();
    before + at.dx
}

/// The place so far from the left edge, in the first row.
fn corner_at(s: &Sheet, mut x: i64) -> Corner {
    let mut col = 0;
    while col + 1 < ed_model::sheet_ops::MAX_COLS && x >= width_of(s, col) {
        x -= width_of(s, col);
        col += 1;
    }
    Corner {
        cell: CellRef { row: 0, col },
        dx: x.min(width_of(s, col)),
        dy: 0,
    }
}

fn at_cell(cell: CellRef) -> Anchor {
    Anchor::Cell {
        from: Corner { cell, dx: 0, dy: 0 },
        width: SIZE.0,
        height: SIZE.1,
    }
}

/// Right of the cells, below the drawings that are there.
fn free_cell(sheet: &Sheet, drawings: &[SheetDrawing]) -> CellRef {
    let used = used_extent(sheet);
    let col = used.map_or(0, |(_, last)| last.col + 2);
    let rows_of = |emu: i64| u32::try_from(emu.max(0) / CELL.1 + 1).unwrap_or(u32::MAX);
    let cols_of = |emu: i64| u32::try_from(emu.max(0) / CELL.0 + 1).unwrap_or(u32::MAX);
    let ends = drawings.iter().map(|d| match d.anchor {
        Anchor::Cells { to, .. } => (to.cell.row, to.cell.col),
        Anchor::Cell {
            from,
            width,
            height,
        } => (
            from.cell.row.saturating_add(rows_of(height)),
            from.cell.col.saturating_add(cols_of(width)),
        ),
        Anchor::Sheet {
            x,
            y,
            width,
            height,
        } => (
            rows_of(y.saturating_add(height)),
            cols_of(x.saturating_add(width)),
        ),
    });
    let below = ends
        .filter(|(_, right)| *right >= col)
        .map(|(row, _)| row.saturating_add(1));
    let row = below
        .max()
        .unwrap_or(used.map_or(0, |(first, _)| first.row));
    // At the edge of the sheet there is no room but on the cells.
    let fits = row + 20 < ed_model::sheet_ops::MAX_ROWS && col + 10 < ed_model::sheet_ops::MAX_COLS;
    match fits {
        true => CellRef { row, col },
        false => CellRef { row: 0, col: 0 },
    }
}

/// Text for XML, on one line.
fn plain(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let kept = words
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{FFFE}' | '\u{FFFF}'));
    kept.take(250).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

const GREY_TEXT: &str = "<a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"65000\"/><a:lumOff val=\"35000\"/></a:schemeClr></a:solidFill>";
const GREY_LINE: &str = "<c:spPr><a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"15000\"/><a:lumOff val=\"85000\"/></a:schemeClr></a:solidFill></a:ln></c:spPr>";
const AXES: [&str; 2] = ["111111111", "222222222"];

fn title(text: &str, size: u32) -> String {
    let text = escape(text);
    format!(
        "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{size}\" b=\"0\">{GREY_TEXT}</a:defRPr></a:pPr><a:r><a:rPr lang=\"en-US\" sz=\"{size}\" b=\"0\">{GREY_TEXT}</a:rPr><a:t>{text}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>"
    )
}

fn series_xml(kind: Kind, i: usize, s: &Series) -> String {
    let mut out = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
    if let Some(name) = &s.name {
        let name = escape(name);
        out += &format!("<c:tx><c:strRef><c:f>{name}</c:f></c:strRef></c:tx>");
    }
    let color = i % 6 + 1;
    out += &match kind {
        Kind::Column | Kind::StackedColumn | Kind::Bar | Kind::StackedBar => {
            "<c:invertIfNegative val=\"0\"/>".to_owned()
        }
        Kind::Line => format!(
            "<c:spPr><a:ln w=\"28575\" cap=\"rnd\"><a:solidFill><a:schemeClr val=\"accent{color}\"/></a:solidFill><a:round/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>"
        ),
        Kind::Scatter => "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/></c:marker>".to_owned(),
        Kind::Area | Kind::Pie | Kind::Doughnut => String::new(),
    };
    let (x, y) = match kind {
        Kind::Scatter => ("xVal", "yVal"),
        _ => ("cat", "val"),
    };
    if let Some(labels) = &s.labels {
        let tag = if s.numbers { "numRef" } else { "strRef" };
        let labels = escape(labels);
        out += &format!("<c:{x}><c:{tag}><c:f>{labels}</c:f></c:{tag}></c:{x}>");
    }
    let values = escape(&s.values);
    out += &format!("<c:{y}><c:numRef><c:f>{values}</c:f></c:numRef></c:{y}>");
    out += match kind {
        Kind::Line | Kind::Scatter => "<c:smooth val=\"0\"/></c:ser>",
        _ => "</c:ser>",
    };
    out
}

/// The chart; its title and those of its axes.
fn write(kind: Kind, series: &[Series], titles: [Option<String>; 3]) -> String {
    let body: String = (0..)
        .zip(series)
        .map(|(i, s)| series_xml(kind, i, s))
        .collect();
    let [one, two] = AXES;
    let axes = format!("<c:axId val=\"{one}\"/><c:axId val=\"{two}\"/>");
    let plot = match kind {
        Kind::Column | Kind::Bar | Kind::StackedColumn | Kind::StackedBar => {
            let across = matches!(kind, Kind::Bar | Kind::StackedBar);
            let dir = if across { "bar" } else { "col" };
            let (grouping, gap, overlap) = match kind {
                Kind::StackedColumn | Kind::StackedBar => ("stacked", 150, 100),
                Kind::Bar => ("clustered", 182, -27),
                _ => ("clustered", 219, -27),
            };
            format!(
                "<c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{body}<c:gapWidth val=\"{gap}\"/><c:overlap val=\"{overlap}\"/>{axes}</c:barChart>"
            )
        }
        Kind::Line => format!(
            "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{body}<c:marker val=\"1\"/>{axes}</c:lineChart>"
        ),
        Kind::Area => format!(
            "<c:areaChart><c:grouping val=\"stacked\"/><c:varyColors val=\"0\"/>{body}{axes}</c:areaChart>"
        ),
        Kind::Pie => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{body}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
        Kind::Doughnut => format!(
            "<c:doughnutChart><c:varyColors val=\"1\"/>{body}<c:firstSliceAng val=\"0\"/><c:holeSize val=\"60\"/></c:doughnutChart>"
        ),
        Kind::Scatter => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{body}{axes}</c:scatterChart>"
        ),
    };
    let [main, x_title, y_title] = titles;
    let axis = |id: &str, other: &str, pos: &str, grid: bool, name: &Option<String>| {
        let grid = match grid {
            true => format!("<c:majorGridlines>{GREY_LINE}</c:majorGridlines>"),
            false => String::new(),
        };
        let name = name.as_deref().map_or(String::new(), |t| title(t, 1000));
        format!(
            "<c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{grid}{name}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>{GREY_LINE}<c:crossAx val=\"{other}\"/><c:crosses val=\"autoZero\"/>"
        )
    };
    let (x_pos, y_pos) = match kind {
        Kind::Bar | Kind::StackedBar => ("l", "b"),
        _ => ("b", "l"),
    };
    let axes = match kind {
        Kind::Pie | Kind::Doughnut => String::new(),
        Kind::Scatter => format!(
            "<c:valAx>{}<c:crossBetween val=\"midCat\"/></c:valAx><c:valAx>{}<c:crossBetween val=\"midCat\"/></c:valAx>",
            axis(one, two, x_pos, true, &x_title),
            axis(two, one, y_pos, true, &y_title)
        ),
        _ => format!(
            "<c:catAx>{}<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx><c:valAx>{}<c:crossBetween val=\"{}\"/></c:valAx>",
            axis(one, two, x_pos, false, &x_title),
            axis(two, one, y_pos, true, &y_title),
            if kind == Kind::Area {
                "midCat"
            } else {
                "between"
            }
        ),
    };
    let named = matches!(series, [s] if s.name.is_some());
    let head = match main {
        Some(text) => format!("{}<c:autoTitleDeleted val=\"0\"/>", title(&text, 1400)),
        // The name of the only series.
        None if named => format!(
            "<c:title><c:overlay val=\"0\"/><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1400\" b=\"0\">{GREY_TEXT}</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr></c:title><c:autoTitleDeleted val=\"0\"/>"
        ),
        None => "<c:autoTitleDeleted val=\"1\"/>".to_owned(),
    };
    let legend = match series.len() > 1 || matches!(kind, Kind::Pie | Kind::Doughnut) {
        true => "<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>",
        false => "",
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/><c:chart>{head}<c:plotArea><c:layout/>{plot}{axes}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"900\">{GREY_TEXT}</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr></c:chartSpace>"
    )
}

/// The charts of a sheet for the model: name, place and cells.
pub(crate) fn charts_json(sheet: &Sheet) -> Vec<Value> {
    let charts = sheet.drawings.iter().filter_map(|d| match &d.kind {
        DrawingKind::Chart(part) => Some((d, part)),
        _ => None,
    });
    charts
        .take(MAX_CHARTS)
        .map(|(d, part)| {
            let refs: Vec<&String> = part.refs.iter().take(12).collect();
            let mut out = json!({"name": d.name, "cells": refs});
            if let Anchor::Cells { from, .. } | Anchor::Cell { from, .. } = d.anchor {
                out["place"] = json!(cell_name(from.cell));
            }
            out
        })
        .collect()
}

/// The arguments of `insert_charts`.
pub(super) fn schema() -> Value {
    object(
        json!({
            "charts": list(
                json!({
                    "kind": {"type": "string", "enum": KINDS},
                    "values": {"type": "array", "items": {"type": "string"}, "description": "The cells with the numbers, one range for each series, with its heading: [\"C1:C13\"]."},
                    "labels": text("The cells with the names or dates along the axis, one column or row: A1:A13."),
                    "title": text("Say what the chart shows."),
                    "x_title": text("Title of the axis with the labels."),
                    "y_title": text("Title of the axis with the values, such as a unit."),
                    "place": text("Cell for its top left corner. Default: beside the cells."),
                    "replaces": text("Name of a chart that this one takes the place of."),
                }),
                &["kind", "values"],
            ),
            "delete": {"type": "array", "items": {"type": "string"}, "description": "Names of charts to delete."},
            "sheet": {"type": "string", "description": "Sheet of the charts to delete. Default: the active sheet."},
        }),
        &[],
    )
}
