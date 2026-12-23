//! Lays a chart out in a box and draws it.

use std::f32::consts::PI;

use ed_render::{Color, DisplayList, PathCmd, Point, Rect};
use ed_text::{ShapedText, Shaper};

use crate::axes::{Frame, Group, draw_group};
use crate::color::{Theme, ThemeSlot, default_color};
use crate::extras::trend_name;
use crate::ink::{Font, Ink, PT, arc, outline, polygon};
use crate::model::*;
use crate::{round, space, special_draw};

/// Data labels past this many are not drawn.
const MAX_DATA_LABELS: usize = 5000;
const MAX_LEGEND: usize = 500;

pub struct Options<'a> {
    pub theme: Theme,
    /// Shows a number with a format code. The default is
    /// [`crate::format_number`], which knows no dates.
    pub format: &'a dyn Fn(f64, &str) -> String,
    /// Paint a white background when the file does not say: right for
    /// spreadsheets, not for slides.
    pub background: bool,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options {
            theme: Theme::default(),
            format: &crate::format_number,
            background: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Bar(Rect),
    /// A point of a line, area or scatter chart.
    Point(Point),
    /// Angles are in degrees clockwise from the top.
    Slice {
        center: Point,
        inner: f32,
        outer: f32,
        start: f32,
        sweep: f32,
    },
}

/// Where one data point was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Positions in [`Chart::plots`], [`Plot::series`] and its values.
    pub plot: usize,
    pub series: usize,
    pub point: usize,
    pub place: Place,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub list: DisplayList,
    /// The plot without titles, legend and axis labels.
    pub plot: Rect,
    pub marks: Vec<Mark>,
}

pub(crate) struct Ctx<'a, S: Shaper + ?Sized> {
    pub chart: &'a Chart,
    pub options: &'a Options<'a>,
    pub ink: Ink<'a, S>,
    pub marks: Vec<Mark>,
    pub canvas: Rect,
    /// The plot in the file that `chart` stands for, and what is drawn over.
    special: Option<(&'a Plot, &'a special_draw::Over)>,
    /// Data labels, drawn over everything else: centre, text, font.
    labels: Vec<(Point, ShapedText, Font)>,
}

/// Draws `chart` into a box of `width` by `height` logical pixels with its
/// corner at the origin. Text is sized for the chart at its real size, so
/// scale the result to zoom.
pub fn draw<S: Shaper + ?Sized>(
    chart: &Chart,
    shaper: &S,
    options: &Options<'_>,
    width: f32,
    height: f32,
) -> Drawing {
    if !(width >= 1.0 && height >= 1.0) {
        return Drawing::default();
    }
    let canvas = Rect::new(0.0, 0.0, width.min(20_000.0), height.min(20_000.0));
    let stand = special_draw::stand(chart, options);
    let of_file = |p: &&Plot| matches!(p.kind, PlotKind::Special(_));
    let special = stand.as_ref().map(|s| &s.over);
    let special = chart.plots.iter().find(of_file).zip(special);
    let chart = stand.as_ref().map_or(chart, |s| &s.chart);
    let mut cx = Ctx {
        chart,
        options,
        ink: Ink {
            shaper,
            theme: &options.theme,
            base: &chart.style,
            items: Vec::new(),
        },
        marks: Vec::new(),
        canvas,
        special,
        labels: Vec::new(),
    };
    let white = cx.ink.theme_color(ThemeSlot::Light1);
    let auto = |c: Color| options.background.then_some(c);
    cx.ink
        .boxed(canvas, &chart.shape, auto(white), auto(Color(0xD9D9D9FF)));

    let pad = (width.min(height) * 0.03).min(9.0);
    let mut free = inset(canvas, pad, pad, pad, pad);
    cx.title(&mut free);
    cx.legend(&mut free);

    let mut plot = free;
    let place = &chart.plot_layout;
    let manual = manual_rect(place, canvas);
    if let Some(r) = manual {
        plot = r;
    }
    let drawn = |p: &&Plot| !matches!(p.kind, PlotKind::Unsupported(_));
    if chart.plots.iter().any(|p| drawn(&p)) {
        plot = cx.plots(plot, manual.is_some() && place.inner);
    } else if let Some(name) = chart.unsupported().next() {
        let font = cx.ink.font(&TextStyle::default(), 10.0, false);
        let text = format!("This chart type cannot be shown yet ({name})");
        let text = cx.ink.fit(&text, &font, free.w);
        cx.ink.centered(center(free), text, &font);
    }
    for (at, text, font) in std::mem::take(&mut cx.labels) {
        cx.ink.centered(at, text, &font);
    }
    Drawing {
        list: DisplayList {
            items: cx.ink.items,
        },
        plot,
        marks: cx.marks,
    }
}

pub(crate) fn inset(r: Rect, left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    Rect::new(
        r.x + left,
        r.y + top,
        (r.w - left - right).max(0.0),
        (r.h - top - bottom).max(0.0),
    )
}

pub(crate) fn center(r: Rect) -> Point {
    Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn manual_rect(m: &ManualLayout, canvas: Rect) -> Option<Rect> {
    let (x, y) = (m.x? * canvas.w, m.y? * canvas.h);
    Some(Rect::new(
        x,
        y,
        (m.w? * canvas.w).min(canvas.w - x),
        (m.h? * canvas.h).min(canvas.h - y),
    ))
}

/// How a series shows in the legend.
enum Key {
    Box(Option<Color>),
    Line(Option<Color>, f32, Option<MarkerInk>),
}

#[derive(Clone, Copy)]
pub(crate) struct MarkerInk {
    pub symbol: Symbol,
    /// Pixels across.
    pub size: f32,
    pub fill: Option<Color>,
    pub line: Option<Color>,
}

impl Chart {
    /// What the title says: its own text, or what stands for it.
    pub fn title_shown(&self) -> Option<String> {
        if let Some(own) = &self.title.as_ref()?.text {
            return Some(own.text.clone());
        }
        if self.is_special() {
            return Some("Chart Title".into());
        }
        let mut all = self.plots.iter().flat_map(|p| &p.series);
        Some(
            match (all.next().and_then(|s| s.name.as_ref()), all.next()) {
                (Some(name), None) => name.text.clone(),
                _ => "Chart Title".into(),
            },
        )
    }
}

impl<S: Shaper + ?Sized> Ctx<'_, S> {
    fn title(&mut self, free: &mut Rect) {
        let chart = self.chart;
        let (Some(title), Some(text)) = (&chart.title, chart.title_shown()) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let font = self.ink.font(&title.style, 18.0, true);
        let (lines, _) = self.ink.wrap(&text, &font, self.canvas.w * 0.8, 4);
        let height = self.ink.line_height(&font);
        let widest = lines.iter().map(|l| l.width).fold(0.0, f32::max);
        let left = title.layout.x.map(|x| x * self.canvas.w);
        let middle = left.map_or(center(self.canvas).x, |x| x + widest / 2.0);
        let mut y = title.layout.y.map_or(free.y, |y| y * self.canvas.h);
        if !title.overlay {
            *free = inset(*free, 0.0, height * lines.len() as f32 + 6.0, 0.0, 0.0);
        }
        for line in lines {
            self.ink
                .centered(Point::new(middle, y + height / 2.0), line, &font);
            y += height;
        }
    }

    fn legend_entries(&self) -> Vec<(String, Key)> {
        let mut out = Vec::new();
        for plot in &self.chart.plots {
            if matches!(plot.kind, PlotKind::Unsupported(_)) {
                continue;
            }
            if matches!(plot.kind, PlotKind::Surface { .. }) {
                let bands = space::surface_bands(self, plot);
                out.extend(bands.into_iter().map(|(t, c)| (t, Key::Box(c))));
                continue;
            }
            let round = matches!(
                plot.kind,
                PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. }
            );
            if round || varied(plot) {
                let Some(s) = plot.series.first() else {
                    continue;
                };
                let n = s.values.cells.len().min(MAX_LEGEND);
                out.extend((0..n).map(|i| {
                    let key = Key::Box(self.point_fill(plot, s, i));
                    (self.category(s.categories.as_ref(), i), key)
                }));
                continue;
            }
            for (i, s) in plot.series.iter().enumerate().take(MAX_LEGEND) {
                let name = match &s.name {
                    Some(n) => n.text.clone(),
                    None => format!("Series{}", i + 1),
                };
                let key = match plot.kind {
                    PlotKind::Line { .. } if plot.three_d => Key::Box(self.series_fill(s)),
                    PlotKind::Line { .. }
                    | PlotKind::Scatter { .. }
                    | PlotKind::Stock
                    | PlotKind::Radar { filled: false, .. } => {
                        let (line, width) = self.series_line(plot, s);
                        Key::Line(line, width, self.marker(plot, s, None))
                    }
                    _ => Key::Box(self.series_fill(s)),
                };
                out.push((name, key));
            }
        }
        // After all series, as Office has them.
        for plot in &self.chart.plots {
            for (i, s) in plot.series.iter().enumerate().take(MAX_LEGEND) {
                for t in &s.trends {
                    let own = s.name.as_ref().map(|n| n.text.clone());
                    let own = own.unwrap_or_else(|| format!("Series{}", i + 1));
                    let (color, width) = self.trend_line(plot, s, t);
                    out.push((trend_name(t, &own), Key::Line(color, width, None)));
                }
            }
        }
        out.truncate(MAX_LEGEND);
        out
    }

    fn legend(&mut self, free: &mut Rect) {
        let chart = self.chart;
        let Some(legend) = &chart.legend else { return };
        let font = self.ink.font(&legend.style, 10.0, false);
        let height = self.ink.line_height(&font) * 1.15;
        let key = |k: &Key| match k {
            Key::Box(_) => font.size * 0.6,
            Key::Line(..) => font.size * 2.0,
        };
        let (gap, between) = (font.size * 0.4, font.size);
        let side = matches!(
            legend.position,
            LegendPosition::Left | LegendPosition::Right | LegendPosition::TopRight
        );
        let widest = free.w * if side { 0.3 } else { 0.9 };
        let entries: Vec<(ShapedText, Key, f32)> = self
            .legend_entries()
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !legend.hidden.contains(i))
            .map(|(_, (name, k))| {
                let before = key(&k) + gap;
                let text = self.ink.fit(&name, &font, widest - before);
                let w = before + text.width;
                (text, k, w)
            })
            .collect();
        if entries.is_empty() || free.w < 1.0 || free.h < 1.0 {
            return;
        }
        // Rows of entries; at the side each has its own.
        let mut rows: Vec<(Vec<_>, f32)> = Vec::new();
        for e in entries {
            let w = e.2;
            match rows.last_mut() {
                Some((row, used)) if !side && *used + between + w <= free.w => {
                    row.push(e);
                    *used += between + w;
                }
                _ => rows.push((vec![e], w)),
            }
        }
        let room = free.h * if side { 1.0 } else { 0.35 };
        rows.truncate(((room / height) as usize).max(1));
        let w = rows.iter().map(|r| r.1).fold(0.0, f32::max);
        let h = rows.len() as f32 * height;
        let mut at = Point::new(
            free.x + (free.w - w) / 2.0,
            free.y + ((free.h - h) / 2.0).max(0.0),
        );
        let mut rest = *free;
        match legend.position {
            LegendPosition::Right | LegendPosition::TopRight => {
                at.x = free.x + free.w - w;
                rest.w = (rest.w - w - between).max(0.0);
                if legend.position == LegendPosition::TopRight {
                    at.y = free.y;
                }
            }
            LegendPosition::Left => {
                at.x = free.x;
                rest = inset(rest, w + between, 0.0, 0.0, 0.0);
            }
            LegendPosition::Top => {
                at.y = free.y;
                rest = inset(rest, 0.0, h + gap, 0.0, 0.0);
            }
            LegendPosition::Bottom => {
                at.y = free.y + free.h - h;
                rest = inset(rest, 0.0, 0.0, 0.0, h + gap);
            }
        }
        if !legend.overlay {
            *free = rest;
        }
        at.x = legend.layout.x.map_or(at.x, |x| x * self.canvas.w);
        at.y = legend.layout.y.map_or(at.y, |y| y * self.canvas.h);
        for (row, used) in rows {
            let mut x = at.x + if side { 0.0 } else { (w - used) / 2.0 };
            let middle = at.y + height / 2.0;
            for (text, k, width) in row {
                let kw = key(&k);
                match k {
                    Key::Box(color) => {
                        let r = Rect::new(x, middle - kw / 2.0, kw, kw);
                        self.ink.rect(r, color);
                    }
                    Key::Line(color, stroke, marker) => {
                        let (a, b) = (Point::new(x, middle), Point::new(x + kw, middle));
                        self.ink.line(a, b, stroke, color);
                        if let Some(m) = marker {
                            self.symbol(Point::new(x + kw / 2.0, middle), &m);
                        }
                    }
                }
                let y = middle + (text.ascent - text.descent) / 2.0;
                self.ink.text(x + kw + gap, y, text, &font);
                x += width + between;
            }
            at.y += height;
        }
    }

    /// Draws every plot; returns the plot area.
    fn plots(&mut self, area: Rect, inner: bool) -> Rect {
        let chart = self.chart;
        if let Some((plot, special_draw::Over::Tree(tree))) = self.special {
            special_draw::fields(self, plot, tree, area);
            return area;
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut radars = Vec::new();
        let mut out = area;
        for (i, p) in chart.plots.iter().enumerate() {
            match p.kind {
                PlotKind::Unsupported(_) => {}
                PlotKind::Pie { start } if p.three_d => space::pie(self, i, area, start),
                PlotKind::Pie { start } => self.pie(i, area, start, None),
                PlotKind::OfPie { .. } => round::of_pie(self, i, area),
                PlotKind::Radar { .. } => radars.push(i),
                // One with depth has the chart for itself.
                _ if space::has_depth(p) => {
                    out = space::draw(self, i, area);
                }
                PlotKind::Doughnut { start, hole } => self.pie(i, area, start, Some(hole)),
                _ => match groups.iter_mut().find(|g| g.axes == p.axes) {
                    Some(g) => g.plots.push(i),
                    None => groups.push(Group::new(chart, i)),
                },
            }
        }
        if !radars.is_empty() {
            out = round::radars(self, &radars, area);
        }
        // Two sets of axes is all a chart can have.
        groups.truncate(2);
        if groups.is_empty() {
            return out;
        }
        for g in &mut groups {
            g.measure(chart);
        }
        let frame = Frame::fit(self, &mut groups, area, inner);
        if frame.plot.w >= 1.0 && frame.plot.h >= 1.0 {
            out = frame.plot;
            self.ink.boxed(out, &chart.plot_shape, None, None);
            draw_group(self, &groups, &frame);
            if let Some((plot, over)) = self.special {
                special_draw::over(self, plot, over, &groups[0], out);
            }
        }
        out
    }

    /// The text of category `i`; numbered when the chart has no names.
    pub fn category(&self, data: Option<&Data>, i: usize) -> String {
        self.category_as(data, None, i)
    }

    /// The same, with numbers shown by `format` if given.
    pub fn category_as(&self, data: Option<&Data>, format: Option<&str>, i: usize) -> String {
        let Some(d) = data.filter(|d| !d.cells.is_empty()) else {
            return (i + 1).to_string();
        };
        match d.cells.get(i) {
            Some(Cell::Text(t)) => t.clone(),
            Some(Cell::Number(v)) => {
                (self.options.format)(*v, format.or(d.format.as_deref()).unwrap_or("General"))
            }
            _ => String::new(),
        }
    }

    pub fn series_fill(&self, s: &Series) -> Option<Color> {
        let auto = default_color(s.index).resolve(self.ink.theme);
        self.ink.fill(&s.shape.fill, Some(auto))
    }

    pub fn point_fill(&self, plot: &Plot, s: &Series, i: usize) -> Option<Color> {
        let own = s.points.get(&i).map_or(&Fill::Auto, |p| &p.shape.fill);
        let fill = match (own, &s.shape.fill) {
            (Fill::Auto, Fill::Auto) if varied(plot) => {
                Some(default_color(i).resolve(self.ink.theme))
            }
            _ => self.series_fill(s),
        };
        self.ink.fill(own, fill)
    }

    /// Colour and width of a series drawn as a line.
    pub fn series_line(&self, plot: &Plot, s: &Series) -> (Option<Color>, f32) {
        let auto = match plot.kind {
            PlotKind::Scatter { lines: false, .. } => None,
            PlotKind::Bubble { .. } | PlotKind::Bar { .. } => self.series_fill(s),
            _ => Some(default_color(s.index).resolve(self.ink.theme)),
        };
        let width = s.shape.line_width.unwrap_or(2.25) * PT;
        (self.ink.fill(&s.shape.line, auto), width)
    }

    /// Colour and width of a trend line.
    pub fn trend_line(&self, plot: &Plot, s: &Series, t: &Trend) -> (Option<Color>, f32) {
        let own = self.series_line(plot, s).0.or_else(|| self.series_fill(s));
        let width = t.shape.line_width.unwrap_or(1.5) * PT;
        (self.ink.fill(&t.shape.line, own), width)
    }

    /// The marker of a series, or of its point `i`.
    pub fn marker(&self, plot: &Plot, s: &Series, i: Option<usize>) -> Option<MarkerInk> {
        const AUTO: [Symbol; 9] = [
            Symbol::Diamond,
            Symbol::Square,
            Symbol::Triangle,
            Symbol::X,
            Symbol::Star,
            Symbol::Circle,
            Symbol::Plus,
            Symbol::Dot,
            Symbol::Dash,
        ];
        let point = i.and_then(|i| s.points.get(&i));
        let own = point.and_then(|p| p.marker.as_ref()).or(s.marker.as_ref());
        let on = match plot.kind {
            PlotKind::Line { markers, .. } | PlotKind::Radar { markers, .. } => markers,
            PlotKind::Scatter { .. } => true,
            _ => false,
        };
        let symbol = match own.map(|m| &m.symbol) {
            None if !on => return None,
            Some(MarkerSymbol::None) => return None,
            Some(MarkerSymbol::Shape(symbol)) => *symbol,
            _ => AUTO[s.index % AUTO.len()],
        };
        let auto = match self.series_line(plot, s).0 {
            Some(c) => c,
            None => default_color(s.index).resolve(self.ink.theme),
        };
        let shape = own.map(|m| m.shape.clone()).unwrap_or_default();
        Some(MarkerInk {
            symbol,
            size: own.and_then(|m| m.size).unwrap_or(5.0) * PT,
            fill: self.ink.fill(&shape.fill, Some(auto)),
            line: self.ink.fill(&shape.line, Some(auto)),
        })
    }

    pub fn symbol(&mut self, c: Point, m: &MarkerInk) {
        let r = m.size / 2.0;
        let p = |x: f32, y: f32| Point::new(c.x + x * r, c.y + y * r);
        let filled = match m.symbol {
            Symbol::Circle => {
                let mut out = Vec::new();
                arc(&mut out, c, r, 0.0, 2.0 * PI, true);
                out.push(PathCmd::Close);
                out
            }
            Symbol::Square => outline(Rect::new(c.x - r, c.y - r, m.size, m.size)),
            Symbol::Diamond => polygon(&[p(0.0, -1.0), p(1.0, 0.0), p(0.0, 1.0), p(-1.0, 0.0)]),
            Symbol::Triangle => polygon(&[p(0.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)]),
            Symbol::Dash => polygon(&[p(-1.0, -0.2), p(1.0, -0.2), p(1.0, 0.2), p(-1.0, 0.2)]),
            Symbol::Dot => polygon(&[p(0.0, -0.2), p(1.0, -0.2), p(1.0, 0.2), p(0.0, 0.2)]),
            Symbol::X | Symbol::Star | Symbol::Plus => {
                let mut out = Vec::new();
                let mut stroke = |a: Point, b: Point| {
                    out.extend([PathCmd::MoveTo(a), PathCmd::LineTo(b)]);
                };
                if m.symbol != Symbol::Plus {
                    stroke(p(-1.0, -1.0), p(1.0, 1.0));
                    stroke(p(-1.0, 1.0), p(1.0, -1.0));
                }
                if m.symbol != Symbol::X {
                    stroke(p(0.0, -1.0), p(0.0, 1.0));
                }
                if m.symbol == Symbol::Plus {
                    stroke(p(-1.0, 0.0), p(1.0, 0.0));
                }
                self.ink.path(out, m.line, Some(PT));
                return;
            }
        };
        self.ink.path(filled.clone(), m.fill, None);
        self.ink.path(filled, m.line, Some(0.75 * PT));
    }

    /// The data label of a point, shaped, with where it wants to be.
    /// `share` is a pie slice's part of the whole.
    pub fn data_label(
        &self,
        plot: &Plot,
        s: &Series,
        i: usize,
        share: Option<f64>,
    ) -> Option<(ShapedText, Font, Option<LabelPosition>)> {
        let spec = match s.point_labels.get(&i) {
            Some(own) => own.as_ref()?,
            None => s.labels.as_ref().or(plot.labels.as_ref())?,
        };
        let mut parts: Vec<String> = Vec::new();
        if let Some(text) = &spec.text {
            parts.push(text.clone());
        } else {
            if spec.series
                && let Some(n) = &s.name
            {
                parts.push(n.text.clone());
            }
            if spec.category {
                parts.push(self.category(s.categories.as_ref(), i));
            }
            let format = spec.format.as_deref();
            if spec.value {
                let code = format.or(s.values.format.as_deref()).unwrap_or("General");
                parts.push((self.options.format)(s.values.number(i)?, code));
            }
            if spec.size
                && let Some(v) = s.sizes.as_ref().and_then(|d| d.number(i))
            {
                parts.push((self.options.format)(v, format.unwrap_or("General")));
            }
            if spec.percent
                && let Some(share) = share
            {
                let code = format.filter(|f| f.contains('%')).unwrap_or("0%");
                parts.push((self.options.format)(share, code));
            }
        }
        let text = parts.join(spec.separator.as_deref().unwrap_or(", "));
        if text.trim().is_empty() {
            return None;
        }
        let font = self.ink.font(&spec.style, 10.0, false);
        let text = self.ink.fit(&text, &font, self.canvas.w * 0.4);
        Some((text, font, spec.position))
    }

    /// Queues a data label, kept inside the chart.
    pub fn put_label(&mut self, at: Point, text: ShapedText, font: Font) {
        if self.labels.len() >= MAX_DATA_LABELS {
            return;
        }
        let (hw, hh) = (text.width / 2.0, (text.ascent + text.descent) / 2.0);
        let keep = |v: f32, half: f32, size: f32| v.min(size - half).max(half);
        let at = Point::new(keep(at.x, hw, self.canvas.w), keep(at.y, hh, self.canvas.h));
        self.labels.push((at, text, font));
    }

    /// A pie, or with `hole` a doughnut: one ring for each series.
    fn pie(&mut self, index: usize, area: Rect, start: f32, hole: Option<f32>) {
        let chart = self.chart;
        let plot = &chart.plots[index];
        let rings = if hole.is_some() { plot.series.len() } else { 1 };
        let pull = |s: &Series, i: usize| {
            let own = s.points.get(&i).and_then(|p| p.explosion);
            own.unwrap_or(s.explosion) / 100.0
        };
        let mut most_pull = 0.0f32;
        // Room for labels outside the pie.
        let (mut side, mut above) = (0.0f32, 0.0f32);
        for s in plot.series.iter().take(rings) {
            most_pull = most_pull.max(s.explosion / 100.0);
            for i in s.points.keys() {
                most_pull = most_pull.max(pull(s, *i));
            }
            if hole.is_some() {
                continue;
            }
            for i in 0..s.values.cells.len().min(200) {
                if let Some((
                    text,
                    _,
                    None | Some(LabelPosition::BestFit | LabelPosition::OutsideEnd),
                )) = self.data_label(plot, s, i, Some(1.0))
                {
                    side = side.max(text.width + 6.0);
                    above = above.max(text.ascent + text.descent + 6.0);
                }
            }
        }
        let small = area.w.min(area.h) / 2.0;
        let room = (area.w / 2.0 - side).min(area.h / 2.0 - above);
        let radius = room.max(small / 2.0) / (1.0 + most_pull);
        if radius < 1.0 {
            return;
        }
        let hole = hole.unwrap_or(0.0) * radius;
        let ring = (radius - hole) / rings.max(1) as f32;
        for (si, s) in plot.series.iter().enumerate().take(rings) {
            let (inner, outer) = (hole + ring * si as f32, hole + ring * (si as f32 + 1.0));
            let n = s.values.cells.len();
            let size = |i: usize| s.values.number(i).unwrap_or(0.0).abs();
            // Shares of the largest keep the total of extreme values finite.
            let largest = (0..n).map(size).fold(0.0, f64::max);
            if largest <= 0.0 {
                continue;
            }
            let total: f64 = (0..n).map(|i| size(i) / largest).sum();
            let mut done = 0.0f64;
            for i in 0..n {
                let share = size(i) / largest / total;
                if share <= 0.0 {
                    continue;
                }
                let from = (start as f64).to_radians() + done * std::f64::consts::TAU;
                done += share;
                let (a, sweep) = (from as f32, (share * std::f64::consts::TAU) as f32);
                let mid = a + sweep / 2.0;
                let out = |r: f32, c: Point| Point::new(c.x + r * mid.sin(), c.y - r * mid.cos());
                let c = out(radius * pull(s, i), center(area));
                self.slice(plot, s, i, c, (inner, outer), (a, sweep));
                self.marks.push(Mark {
                    plot: index,
                    series: si,
                    point: i,
                    place: Place::Slice {
                        center: c,
                        inner,
                        outer,
                        start: (from.to_degrees() % 360.0) as f32,
                        sweep: (share * 360.0) as f32,
                    },
                });
                let Some((text, font, position)) = self.data_label(plot, s, i, Some(share)) else {
                    continue;
                };
                let r = match hole > 0.0 || rings > 1 {
                    true => (inner + outer) / 2.0,
                    false => round::pie_label(&text, position, mid, sweep, outer),
                };
                self.put_label(out(r, c), text, font);
            }
        }
    }

    pub fn slice(
        &mut self,
        plot: &Plot,
        s: &Series,
        i: usize,
        c: Point,
        (inner, outer): (f32, f32),
        (a, sweep): (f32, f32),
    ) {
        let full = sweep > 2.0 * PI - 1e-4;
        let mut path = Vec::new();
        arc(&mut path, c, outer, a, a + sweep, true);
        if inner > 0.0 {
            // Back along the inner edge, so that the hole stays open.
            if full {
                path.push(PathCmd::Close);
            }
            arc(&mut path, c, inner, a + sweep, a, full);
        } else if !full {
            path.push(PathCmd::LineTo(c));
        }
        path.push(PathCmd::Close);
        let fill = self.point_fill(plot, s, i);
        self.ink.path(path.clone(), fill, None);
        let own = s.points.get(&i).map(|p| &p.shape);
        let shape = match own {
            Some(o) if o.line != Fill::Auto => o,
            _ => &s.shape,
        };
        let line = self.ink.fill(&shape.line, None);
        let width = shape.line_width.unwrap_or(0.75) * PT;
        self.ink.path(path, line, Some(width));
    }
}

/// Whether each point has a colour, and a legend entry, of its own.
pub(crate) fn varied(plot: &Plot) -> bool {
    match plot.kind {
        PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. } => {
            plot.vary_colors
        }
        PlotKind::Bar { .. } => plot.vary_colors && plot.series.len() == 1,
        _ => false,
    }
}
