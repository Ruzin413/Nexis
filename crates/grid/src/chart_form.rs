//! The dialog that changes a chart. The chart on the sheet shows every
//! change at once; OK keeps them as one undo step.

use std::sync::Arc;

use ed_chart::{
    Axis, AxisKind, Blanks, Chart, ChartColor, DataTable, ErrorBars, ErrorSize, Fill,
    LabelPosition, Labels, LegendPosition, Marker, MarkerSymbol, PlotKind, Shape, Symbol,
    ThemeSlot, TickLabels, Trend, TrendKind,
};
use ed_model::sheet::CellValue;
use gpui::{Context, SharedString};

use crate::book::Book;
use crate::chart_edit::{self as edit, DrawnAs};
use crate::charts::{ChartKind, LOOK, sheet_area};
use crate::entry::{Entry, parse_entry};
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::view::SheetView;

const LEGENDS: [(Option<LegendPosition>, &str); 5] = [
    (None, "None"),
    (Some(LegendPosition::Bottom), "Below"),
    (Some(LegendPosition::Right), "On the right"),
    (Some(LegendPosition::Top), "Above"),
    (Some(LegendPosition::Left), "On the left"),
];

const BLANKS: [(Blanks, &str); 3] = [
    (Blanks::Gap, "Leave a gap"),
    (Blanks::Zero, "Count as zero"),
    (Blanks::Span, "Join the line"),
];

const COLORS: [(Option<Tint>, &str); 13] = [
    (None, "Automatic"),
    (Some(Tint::Accent(0)), "Blue"),
    (Some(Tint::Accent(1)), "Orange"),
    (Some(Tint::Accent(2)), "Gray"),
    (Some(Tint::Accent(3)), "Gold"),
    (Some(Tint::Accent(4)), "Light blue"),
    (Some(Tint::Accent(5)), "Green"),
    (Some(Tint::Fixed(0xC00000FF)), "Dark red"),
    (Some(Tint::Fixed(0xFF0000FF)), "Red"),
    (Some(Tint::Fixed(0x7030A0FF)), "Purple"),
    (Some(Tint::Fixed(0xFF66CCFF)), "Pink"),
    (Some(Tint::Fixed(0x203864FF)), "Dark blue"),
    (Some(Tint::Fixed(0x000000FF)), "Black"),
];

/// A color of the theme, or 0xRRGGBBAA.
#[derive(Clone, Copy)]
enum Tint {
    Accent(u8),
    Fixed(u32),
}

impl Tint {
    fn color(self) -> ChartColor {
        match self {
            Tint::Accent(i) => ChartColor::theme(ThemeSlot::Accent(i)),
            Tint::Fixed(c) => ChartColor::fixed(c),
        }
    }
}

const DRAWN: [(DrawnAs, &str); 3] = [
    (DrawnAs::Columns, "Columns"),
    (DrawnAs::Line, "Line"),
    (DrawnAs::Area, "Area"),
];

/// Name, value, percent.
const LABELS: [((bool, bool, bool), &str); 6] = [
    ((false, false, false), "None"),
    ((false, true, false), "Value"),
    ((false, false, true), "Share in %"),
    ((true, false, false), "Name"),
    ((true, true, false), "Name and value"),
    ((true, false, true), "Name and share"),
];

const PLACES: [(Option<LabelPosition>, &str); 7] = [
    (None, "Automatic"),
    (Some(LabelPosition::OutsideEnd), "Outside the end"),
    (Some(LabelPosition::InsideEnd), "Inside the end"),
    (Some(LabelPosition::Center), "In the middle"),
    (Some(LabelPosition::InsideBase), "At the base"),
    (Some(LabelPosition::Above), "Above"),
    (Some(LabelPosition::Below), "Below"),
];

const TRENDS: [(Option<TrendKind>, &str); 7] = [
    (None, "None"),
    (Some(TrendKind::Linear), "Straight line"),
    (Some(TrendKind::Exponential), "Exponential"),
    (Some(TrendKind::Logarithmic), "Logarithmic"),
    (Some(TrendKind::Power), "Power"),
    (Some(TrendKind::Polynomial(2)), "Curve (second degree)"),
    (Some(TrendKind::MovingAverage(2)), "Average of 2 points"),
];

const ERRORS: [(Option<ErrorSize>, &str); 4] = [
    (None, "None"),
    (Some(ErrorSize::StandardError), "Standard error"),
    (Some(ErrorSize::Percent(5.0)), "5 %"),
    (Some(ErrorSize::Deviation(1.0)), "Standard deviation"),
];

/// What a list says for a setting it does not offer.
const OTHER: &str = "As it is";

/// What the dialog changes. `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartEdit {
    pub kind: Option<ChartKind>,
    /// Empty for none.
    pub title: Option<String>,
    /// `b`, `r`, `t` or `l`, or empty for none.
    pub legend: Option<&'static str>,
}

impl Book {
    /// Changes a chart, as one undo step.
    pub fn edit_chart(
        &mut self,
        sheet: usize,
        index: usize,
        change: &ChartEdit,
    ) -> Result<(), String> {
        let chart = self.chart(sheet, index);
        let mut c = Chart::clone(&*chart.ok_or("This chart cannot be read")?);
        if let Some(kind) = change.kind {
            c = ed_chart::Kind::from(kind).apply(&c, &LOOK);
        }
        if let Some(title) = &change.title {
            edit::set_title(&mut c, title);
        }
        if let Some(place) = change.legend {
            let place = match place {
                "b" => Some(LegendPosition::Bottom),
                "t" => Some(LegendPosition::Top),
                "l" => Some(LegendPosition::Left),
                "r" => Some(LegendPosition::Right),
                _ => None,
            };
            edit::set_legend(&mut c, place);
        }
        self.change_chart(sheet, index, "Change chart", c)
    }
}

// The places of the controls.
const SET: usize = 0;
const TITLE: usize = 1;
const LEGEND: usize = 2;
const NUMBERS: usize = 3;
const EMPTY: usize = 4;
const AXIS: usize = 5;
const AXIS_TITLE: usize = 6;
const LEAST: usize = 7;
const MOST: usize = 8;
const STEP: usize = 9;
const GRID: usize = 10;
const FINE: usize = 11;
const LOG: usize = 12;
const REVERSED: usize = 13;
const SHOWN: usize = 14;
const SERIES: usize = 15;
const NAME: usize = 16;
const COLOR: usize = 17;
const DRAWN_AS: usize = 18;
const SECOND: usize = 19;
const LABEL: usize = 20;
const PLACE: usize = 21;
const TREND: usize = 22;
const EQUATION: usize = 23;
const ERROR: usize = 24;
const SMOOTH: usize = 25;
const MARKERS: usize = 26;
const CELLS: usize = 27;

const SETS: [&str; 4] = ["Title and legend", "Axes", "One series", "Cells"];

// What the buttons send.
const KIND: usize = 0;
const DELETE: usize = 1;
const SWITCH: usize = 2;
const DROP: usize = 3;

struct EditChart {
    index: usize,
    /// As it was, and with the changes so far.
    before: Arc<Chart>,
    chart: Chart,
    /// What the controls were filled from.
    set: usize,
    axis: usize,
    series: usize,
    /// The cells the data came from, as they were filled in.
    cells: String,
    by_rows: bool,
    /// A box whose text cannot be used.
    wrong: Option<String>,
}

/// The place of what `is` accepts in a list, or of the entry after the last.
fn find<T>(list: &[(T, &str)], is: impl Fn(&T) -> bool) -> usize {
    list.iter().position(|x| is(&x.0)).unwrap_or(list.len())
}

/// A list, with a last entry for what it does not offer when that is chosen.
fn offer<T>(list: &[(T, &str)], at: usize) -> Control {
    let mut names: Vec<&str> = list.iter().map(|x| x.1).collect();
    if at >= list.len() {
        names.push(OTHER);
    }
    choice(&names, at)
}

fn put(controls: &[Control], i: usize, text: &str, cx: &mut Context<SheetView>) {
    if let Some(Control::Text(f)) = controls.get(i) {
        f.update(cx, |f, cx| f.set_text(text, cx));
    }
}

fn number(v: Option<f64>) -> String {
    v.map(ed_formula::number_to_text).unwrap_or_default()
}

/// The number or date in a box; empty for none.
fn typed(text: &str, what: &str) -> Result<Option<f64>, String> {
    match parse_entry(text.trim(), false) {
        Ok(Entry::Clear) => Ok(None),
        Ok(Entry::Value {
            value: CellValue::Number(n),
            ..
        }) => Ok(Some(n)),
        _ => Err(format!("“{what}” takes a number, or nothing")),
    }
}

/// The fill of a series that shows its color.
fn color_of(s: &ed_chart::Series, line: bool) -> &Fill {
    if line { &s.shape.line } else { &s.shape.fill }
}

fn draws_lines(c: &Chart, n: usize) -> bool {
    match edit::shares(c) {
        Some(all) => all.get(n).is_some_and(|s| s.drawn == DrawnAs::Line),
        None => c.plots.first().is_some_and(|p| {
            matches!(
                p.kind,
                PlotKind::Line { .. }
                    | PlotKind::Scatter { .. }
                    | PlotKind::Radar { filled: false, .. }
            )
        }),
    }
}

fn is_round(c: &Chart) -> bool {
    c.axes.is_empty()
}

fn marked(s: &ed_chart::Series) -> bool {
    s.marker
        .as_ref()
        .is_none_or(|m| m.symbol != MarkerSymbol::None)
}

impl EditChart {
    /// The axis the controls are about.
    fn axis_at(&self, n: usize) -> Option<usize> {
        edit::axes(&self.chart).get(n).map(|a| a.0)
    }

    /// Shows what the chart has in the controls.
    fn load(&mut self, controls: &mut [Control], cx: &mut Context<SheetView>) {
        let c = &self.chart;
        put(controls, TITLE, &edit::title_of(c), cx);
        let legend = c.legend.as_ref().map(|l| l.position);
        controls[LEGEND] = offer(&LEGENDS, find(&LEGENDS, |l| *l == legend));
        controls[NUMBERS] = Control::Check(c.table.is_some());
        controls[EMPTY] = offer(&BLANKS, find(&BLANKS, |b| *b == c.blanks));
        self.load_axis(controls, cx);
        self.load_series(controls, cx);
        put(controls, CELLS, &self.cells, cx);
    }

    fn load_axis(&self, controls: &mut [Control], cx: &mut Context<SheetView>) {
        let c = &self.chart;
        let all = edit::axes(c);
        let names: Vec<&str> = all.iter().map(|a| a.1).collect();
        controls[AXIS] = choice(&names, self.axis);
        let Some(a) = all.get(self.axis).and_then(|a| c.axes.get(a.0)) else {
            return;
        };
        put(controls, AXIS_TITLE, &edit::axis_title(a), cx);
        put(controls, LEAST, &number(a.min), cx);
        put(controls, MOST, &number(a.max), cx);
        put(controls, STEP, &number(a.major_unit), cx);
        let set = [
            (GRID, a.major_gridlines.is_some()),
            (FINE, a.minor_gridlines.is_some()),
            (LOG, a.log_base.is_some()),
            (REVERSED, a.reversed),
            (SHOWN, !a.deleted && a.labels != TickLabels::None),
        ];
        for (i, on) in set {
            controls[i] = Control::Check(on);
        }
    }

    fn load_series(&self, controls: &mut [Control], cx: &mut Context<SheetView>) {
        let c = &self.chart;
        let all = edit::series(c);
        let named = |(i, s): (usize, &&ed_chart::Series)| match &s.name {
            Some(n) if !n.text.is_empty() => n.text.clone(),
            _ => format!("Series {}", i + 1),
        };
        let names: Vec<String> = all.iter().enumerate().map(named).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        controls[SERIES] = choice(&names, self.series);
        let Some(s) = all.get(self.series) else {
            return;
        };
        let name = s.name.as_ref().map(|n| n.text.clone());
        put(controls, NAME, &name.unwrap_or_default(), cx);
        let color = color_of(s, draws_lines(c, self.series));
        let color = find(&COLORS, |t| match (t, color) {
            (None, Fill::Auto) => true,
            (Some(t), Fill::Solid(c)) => t.color() == *c,
            _ => false,
        });
        controls[COLOR] = offer(&COLORS, color);
        let share = edit::shares(c).and_then(|all| all.get(self.series).copied());
        let drawn = find(&DRAWN, |d| share.is_some_and(|s| s.drawn == *d));
        controls[DRAWN_AS] = offer(&DRAWN, drawn);
        controls[SECOND] = Control::Check(share.is_some_and(|s| s.second));
        let label = s.labels.clone().unwrap_or_default();
        let shows = (label.category, label.value, label.percent);
        controls[LABEL] = offer(&LABELS, find(&LABELS, |l| *l == shows));
        controls[PLACE] = offer(&PLACES, find(&PLACES, |p| *p == label.position));
        let trend = s.trends.first();
        controls[TREND] = offer(&TRENDS, find(&TRENDS, |t| *t == trend.map(|t| t.kind)));
        controls[EQUATION] = Control::Check(trend.is_some_and(|t| t.show_equation));
        let error = s.errors.first();
        let error = find(&ERRORS, |e| e.as_ref() == error.map(|e| &e.size));
        controls[ERROR] = offer(&ERRORS, error);
        controls[SMOOTH] = Control::Check(s.smooth);
        controls[MARKERS] = Control::Check(marked(s));
    }

    /// Puts what the controls say into the chart. Only what differs from
    /// what they were filled with is touched.
    fn store(
        &mut self,
        view: &SheetView,
        controls: &[Control],
        cx: &Context<SheetView>,
    ) -> Result<(), String> {
        let words = |i| text(controls, i, cx);
        match self.set {
            0 => {
                let title = words(TITLE);
                if title != edit::title_of(&self.chart) {
                    edit::set_title(&mut self.chart, &title);
                }
                let place = self.chart.legend.as_ref().map(|l| l.position);
                if let Some((to, _)) = LEGENDS.get(chosen(controls, LEGEND))
                    && *to != place
                {
                    edit::set_legend(&mut self.chart, *to);
                }
                match (checked(controls, NUMBERS), &self.chart.table) {
                    (true, None) => {
                        self.chart.table = Some(DataTable {
                            across: true,
                            down: true,
                            outline: true,
                            keys: true,
                            ..DataTable::default()
                        });
                    }
                    (false, Some(_)) => self.chart.table = None,
                    _ => {}
                }
                if let Some((to, _)) = BLANKS.get(chosen(controls, EMPTY)) {
                    self.chart.blanks = *to;
                }
                Ok(())
            }
            1 => self.store_axis(controls, words),
            2 => {
                self.store_series(controls, &words(NAME));
                Ok(())
            }
            _ => {
                let cells = words(CELLS);
                match cells == self.cells {
                    true => Ok(()),
                    false => self.take_cells(view, &cells),
                }
            }
        }
    }

    fn store_axis(
        &mut self,
        controls: &[Control],
        words: impl Fn(usize) -> String,
    ) -> Result<(), String> {
        let Some(at) = self.axis_at(self.axis) else {
            return Ok(());
        };
        let title = words(AXIS_TITLE);
        if title != edit::axis_title(&self.chart.axes[at]) {
            edit::set_axis_title(&mut self.chart, at, &title);
        }
        let a = &mut self.chart.axes[at];
        let on = |i| checked(controls, i);
        for (i, lines, share) in [
            (GRID, &mut a.major_gridlines, 0.15),
            (FINE, &mut a.minor_gridlines, 0.05),
        ] {
            if on(i) != lines.is_some() {
                *lines = on(i).then(|| thin_line(share));
            }
        }
        if on(LOG) != a.log_base.is_some() {
            a.log_base = on(LOG).then_some(10.0);
        }
        a.reversed = on(REVERSED);
        if on(SHOWN) != (!a.deleted && a.labels != TickLabels::None) {
            a.deleted = !on(SHOWN);
            if on(SHOWN) {
                a.labels = TickLabels::NextToAxis;
            }
        }
        if a.kind != AxisKind::Value {
            return Ok(());
        }
        let least = typed(&words(LEAST), "From")?;
        let most = typed(&words(MOST), "To")?;
        let step = typed(&words(STEP), "Every")?;
        if least.zip(most).is_some_and(|(a, b)| a >= b) {
            return Err("“From” has to be smaller than “To”".into());
        }
        if step.is_some_and(|s| s <= 0.0) {
            return Err("“Every” has to be more than 0".into());
        }
        (a.min, a.max, a.major_unit) = (least, most, step);
        Ok(())
    }

    fn store_series(&mut self, controls: &[Control], name: &str) {
        let at = self.series;
        if let Some(mut how) = edit::shares(&self.chart)
            && let Some(share) = how.get_mut(at)
        {
            if let Some((drawn, _)) = DRAWN.get(chosen(controls, DRAWN_AS)) {
                share.drawn = *drawn;
            }
            share.second = checked(controls, SECOND);
            edit::mix(&mut self.chart, &how);
        }
        let line = draws_lines(&self.chart, at);
        let Some(s) = edit::series_mut(&mut self.chart, at) else {
            return;
        };
        if name != s.name.as_ref().map_or("", |n| &n.text) {
            s.name = (!name.trim().is_empty()).then(|| ed_chart::TextSource {
                formula: None,
                text: name.trim().to_owned(),
            });
        }
        if let Some((tint, _)) = COLORS.get(chosen(controls, COLOR)) {
            let fill = tint.map_or(Fill::Auto, |t| Fill::Solid(t.color()));
            if *color_of(s, line) != fill {
                if let Some(m) = &mut s.marker {
                    m.shape = Shape {
                        fill: fill.clone(),
                        line: fill.clone(),
                        ..m.shape.clone()
                    };
                }
                match line {
                    true => s.shape.line = fill,
                    false => s.shape.fill = fill,
                }
            }
        }
        if let Some(((category, value, percent), _)) = LABELS.get(chosen(controls, LABEL)) {
            let place = PLACES.get(chosen(controls, PLACE)).map(|p| p.0);
            let any = *category || *value || *percent;
            match any {
                false => s.labels = None,
                true => {
                    let l = s.labels.get_or_insert_with(Labels::default);
                    (l.category, l.value, l.percent) = (*category, *value, *percent);
                    if let Some(place) = place {
                        l.position = place;
                    }
                }
            }
            if !any {
                s.point_labels.clear();
            }
        }
        if let Some((kind, _)) = TRENDS.get(chosen(controls, TREND)) {
            let equation = checked(controls, EQUATION);
            match (kind, s.trends.first_mut()) {
                (None, _) => s.trends.clear(),
                (Some(kind), Some(t)) => {
                    t.kind = *kind;
                    t.show_equation = equation;
                    t.show_fit = equation;
                }
                (Some(kind), None) => s.trends.push(Trend {
                    kind: *kind,
                    forward: 0.0,
                    backward: 0.0,
                    intercept: None,
                    show_equation: equation,
                    show_fit: equation,
                    name: None,
                    shape: Shape::default(),
                }),
            }
        }
        if let Some((size, _)) = ERRORS.get(chosen(controls, ERROR)) {
            match (size, s.errors.first_mut()) {
                (None, _) => s.errors.clear(),
                (Some(size), Some(e)) => e.size = size.clone(),
                (Some(size), None) => s.errors.push(ErrorBars {
                    across: false,
                    plus: true,
                    minus: true,
                    caps: true,
                    size: size.clone(),
                    shape: Shape::default(),
                }),
            }
        }
        s.smooth = line && checked(controls, SMOOTH);
        if line && marked(s) != checked(controls, MARKERS) {
            let symbol = match checked(controls, MARKERS) {
                true => MarkerSymbol::Shape(Symbol::Circle),
                false => MarkerSymbol::None,
            };
            s.marker = Some(Marker {
                symbol,
                size: Some(5.0),
                shape: Shape {
                    fill: s.shape.line.clone(),
                    line: s.shape.line.clone(),
                    line_width: None,
                    ..Shape::default()
                },
            });
        }
    }

    /// Makes the series again from these cells.
    fn take_cells(&mut self, view: &SheetView, cells: &str) -> Result<(), String> {
        let at = view.book.cells_named(view.sheet, cells);
        let (sheet, r) = at.ok_or("Write cells such as A1:C5, or select them")?;
        let kind = ed_chart::Kind::of(&self.chart);
        let kind = kind.unwrap_or(ChartKind::Column.into());
        let (book, rows) = (&view.book, Some(self.by_rows));
        // Other cells may lie the other way.
        let rows = rows.filter(|_| cells == self.cells);
        let new = book.chart_from_as(sheet, r, kind, &LOOK, rows)?;
        self.by_rows = by_rows(&new);
        edit::take_series(&mut self.chart, new);
        self.cells = cells.to_owned();
        self.series = 0;
        Ok(())
    }
}

pub(crate) fn thin_line(share: f32) -> Shape {
    let mut color = ChartColor::theme(ThemeSlot::Dark1);
    color.mods = vec![
        ed_chart::ColorMod::LumMod(share),
        ed_chart::ColorMod::LumOff(1.0 - share),
    ];
    Shape {
        fill: Fill::Auto,
        line: Fill::Solid(color),
        line_width: Some(0.75),
        ..Shape::default()
    }
}

/// Whether the values of a series lie side by side in a row.
pub(crate) fn by_rows(c: &Chart) -> bool {
    let all = edit::series(c);
    let formula = all.first().and_then(|s| s.values.formula.as_deref());
    let rows = formula.and_then(|f| {
        let cells = f.rsplit('!').next()?;
        let (a, b) = cells.split_once(':')?;
        let row = |c: &str| c.rsplit('$').next().map(str::to_owned);
        Some(row(a) == row(b))
    });
    rows.unwrap_or(false)
}

impl Dialog for EditChart {
    fn title(&self) -> SharedString {
        "Chart".into()
    }

    fn beside(&self) -> bool {
        true
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut out = vec![Row::new("Change", [SET])];
        let c = &self.chart;
        match chosen(controls, SET) {
            0 => {
                out.push(Row::new("Title", [TITLE]));
                out.push(Row::new("Legend", [LEGEND]));
                out.push(Row::new("Empty cells", [EMPTY]));
                if !is_round(c) {
                    out.push(Row::new("Numbers in a table below", [NUMBERS]));
                }
            }
            1 if is_round(c) => out.push(Row::new("This kind of chart has no axes", [])),
            1 => {
                out.push(Row::new("Axis", [AXIS]));
                out.push(Row::new("Title", [AXIS_TITLE]));
                let a = self.axis_at(self.axis).and_then(|i| c.axes.get(i));
                let value = a.is_some_and(|a: &Axis| a.kind == AxisKind::Value);
                if value {
                    out.push(Row::new("From", [LEAST]));
                    out.push(Row::new("To", [MOST]));
                    out.push(Row::new("Every", [STEP]));
                    out.push(Row::new("Logarithmic", [LOG]));
                }
                out.push(Row::new("Lines across the chart", [GRID]));
                out.push(Row::new("Fine lines between them", [FINE]));
                out.push(Row::new("Other way round", [REVERSED]));
                out.push(Row::new("Show this axis", [SHOWN]));
            }
            2 => {
                let mut first = Row::new("Series", [SERIES]);
                if edit::series(c).len() > 1 {
                    first.remove = Some(DROP);
                }
                out.push(first);
                out.push(Row::new("Name", [NAME]));
                if !is_round(c) {
                    out.push(Row::new("Color", [COLOR]));
                }
                if edit::shares(c).is_some() {
                    out.push(Row::new("Drawn as", [DRAWN_AS]));
                    out.push(Row::new("On an axis of its own, at the right", [SECOND]));
                }
                out.push(Row::new("Labels", [LABEL]));
                if chosen(controls, LABEL) != 0 {
                    out.push(Row::new("Where", [PLACE]));
                }
                if !is_round(c) {
                    out.push(Row::new("Trend", [TREND]));
                    if chosen(controls, TREND) != 0 {
                        out.push(Row::new("Write its formula", [EQUATION]));
                    }
                    out.push(Row::new("Error bars", [ERROR]));
                }
                if draws_lines(c, self.series) {
                    out.push(Row::new("Smooth line", [SMOOTH]));
                    out.push(Row::new("Points", [MARKERS]));
                }
            }
            _ => {
                let mut cells = Row::new("Cells", [CELLS]);
                cells.buttons = vec![("Switch rows and columns", SWITCH)];
                out.push(Row::new("Cells", [CELLS]));
                cells.controls.clear();
                cells.label = "Or select them on the sheet".into();
                out.push(cells);
            }
        }
        if let Some(wrong) = &self.wrong {
            out.push(Row::new(wrong.clone(), []));
        }
        out
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("Type…", KIND), ("Delete", DELETE)]
    }

    fn ranges(&self) -> &'static [usize] {
        &[CELLS]
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.wrong = self.store(view, controls, cx).err();
        let (set, axis) = (chosen(controls, SET), chosen(controls, AXIS));
        let series = chosen(controls, SERIES);
        if set != self.set || axis != self.axis || series != self.series {
            (self.set, self.axis, self.series) = (set, axis, series);
            self.load(controls, cx);
        }
        view.preview_chart(self.index, &self.chart);
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        match which {
            KIND => {
                view.drawings.picked = Some(self.index);
                // What was changed so far stays.
                let chart = self.chart.clone();
                if chart != *self.before {
                    let done =
                        view.book
                            .change_chart(view.sheet, self.index, "Change chart", chart);
                    view.message = done.err();
                    view.after_book_change(cx);
                }
                view.open_chart_kinds(Some(self.index), 0, cx);
                return true;
            }
            DELETE => {
                view.drawings.picked = Some(self.index);
                view.delete_drawing(cx);
                return true;
            }
            SWITCH => {
                self.by_rows = !self.by_rows;
                let cells = self.cells.clone();
                self.wrong = self.take_cells(view, &cells).err();
            }
            _ => {
                edit::remove_series(&mut self.chart, self.series);
                self.series = 0;
            }
        }
        self.load(controls, cx);
        view.preview_chart(self.index, &self.chart);
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if let Some(wrong) = &self.wrong {
            return Err(wrong.clone());
        }
        if self.chart != *self.before {
            let chart = self.chart.clone();
            let done = view
                .book
                .change_chart(view.sheet, self.index, "Change chart", chart);
            view.after_book_change(cx);
            view.drawings.picked = Some(self.index);
            done?;
        }
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog for the selected chart.
    pub fn open_chart(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.drawings.picked else {
            return;
        };
        let Some(chart) = self.book.chart(self.sheet, index) else {
            return;
        };
        let cells = self.book.chart_cells_used(self.sheet, index);
        let cells = cells.and_then(|(sheet, r)| Some(sheet_area(&self.book.sheet(sheet)?.name, r)));
        let mut dialog = EditChart {
            index,
            chart: Chart::clone(&chart),
            set: 0,
            axis: 0,
            series: 0,
            cells: cells.unwrap_or_default(),
            by_rows: by_rows(&chart),
            before: chart,
            wrong: None,
        };
        let mut controls = Vec::new();
        for i in 0..=CELLS {
            controls.push(match i {
                SET => choice(&SETS, 0),
                TITLE | AXIS_TITLE => self.new_field("", "No title", cx),
                LEAST | MOST | STEP => self.new_field("", "Automatic", cx),
                NAME => self.new_field("", "No name", cx),
                CELLS => self.new_field("", "A1:C5", cx),
                _ => Control::Check(false),
            });
        }
        dialog.load(&mut controls, cx);
        self.open_form(dialog, controls, cx);
    }

    /// Shows a chart as it would be, until the dialog closes.
    pub(crate) fn preview_chart(&mut self, index: usize, chart: &Chart) {
        self.drawings.preview = Some((index, Arc::new(chart.clone())));
    }
}
