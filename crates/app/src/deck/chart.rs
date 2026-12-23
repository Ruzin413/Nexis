//! Charts on slides: the gallery of kinds, and the small sheet with a
//! chart's numbers under the slide.

use std::rc::Rc;
use std::sync::Arc;

use ed_grid::{Book, HostedChart, SheetView};
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Workbook};
use ed_model::slides::{ChartPart, ShapeId, SlideId};
use ed_render::DisplayList;
use ed_slides::charts::{self, Chart, KINDS, Kind, Look, Table};
use ed_ui::actions::SlideChartCommand;
use ed_ui::names::Named;
use ed_ui::theme;
use ed_xlsx::XlsxFile;
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, Focusable, KeyBinding, Subscription,
    Window, actions, canvas, div, prelude::*, px as gpx, rgb,
};

use super::SlidesView;
use super::bar::button;
use crate::sheet::SheetPane;

const GALLERY: &str = "SlideCharts";
/// A picture's size.
pub(crate) const PICTURE: (f32, f32) = (150.0, 96.0);
const ACROSS: usize = 4;
/// On a slide text is read from afar.
pub(super) const LOOK: Look = Look {
    text_size: 12.0,
    framed: false,
};
pub(crate) const SMALL: Look = Look {
    text_size: 5.0,
    framed: false,
};
/// Points of a series in a picture; more cannot be told apart.
const MOST_POINTS: usize = 100;

actions!(
    slide_charts,
    [
        KindLeft, KindRight, KindUp, KindDown, KindGroup, KindOk, KindClose
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(GALLERY);
    vec![
        KeyBinding::new("left", KindLeft, c),
        KeyBinding::new("right", KindRight, c),
        KeyBinding::new("up", KindUp, c),
        KeyBinding::new("down", KindDown, c),
        KeyBinding::new("tab", KindGroup, c),
        KeyBinding::new("enter", KindOk, c),
        KeyBinding::new("escape", KindClose, c),
    ]
}

struct Tile {
    kind: Kind,
    name: &'static str,
    picture: Rc<DisplayList>,
}

/// The gallery of kinds.
struct Gallery {
    /// The chart to draw as another kind; none for a new one.
    change: Option<Chart>,
    group: usize,
    tiles: Vec<Tile>,
    chosen: usize,
    focus: FocusHandle,
}

/// The small sheet under the slide.
struct Numbers {
    slide: SlideId,
    shape: ShapeId,
    pane: Entity<SheetPane>,
    sheet: Entity<SheetView>,
    file: XlsxFile,
    chart: HostedChart,
    /// The book's version that the slide shows.
    version: u64,
    /// What this put on the slide; anything else there came from an undo.
    shown: ChartPart,
    /// All changes while it is open are one undo step.
    merge: u64,
    _watch: Subscription,
}

#[derive(Default)]
pub struct Charts {
    gallery: Option<Gallery>,
    numbers: Option<Numbers>,
    /// Why the numbers cannot be shown.
    pub(super) problem: Option<&'static str>,
    opened: u64,
}

#[cfg(test)]
impl Charts {
    pub(super) fn is_open(&self) -> bool {
        self.gallery.is_some() || self.numbers.is_some() || self.problem.is_some()
    }
}

/// A workbook with these cells in the corner of its only sheet.
pub(crate) fn workbook(rows: &[Vec<charts::Cell>]) -> Workbook {
    let mut sheet = Sheet {
        name: "Sheet1".into(),
        ..Sheet::default()
    };
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let value = match cell {
                charts::Cell::Text(t) if !t.is_empty() => CellValue::Text(t.as_str().into()),
                charts::Cell::Number(v) => CellValue::Number(*v),
                _ => continue,
            };
            let at = CellRef {
                row: r as u32,
                col: c as u32,
            };
            sheet.cells.insert(
                at,
                Cell {
                    value,
                    ..Cell::default()
                },
            );
        }
    }
    Workbook {
        sheets: vec![sheet],
        ..Workbook::default()
    }
}

/// A new chart with the numbers it begins with, and their workbook.
pub(super) fn begin(kind: Kind) -> Result<(String, Vec<u8>), ed_xlsx::Error> {
    let rows = kind.sample();
    let chart = kind.chart(&Table::from_rows(&rows, "Sheet1"), &LOOK);
    let data = ed_xlsx::save_new(&workbook(&rows))?;
    Ok((charts::write(&chart), data))
}

/// The picture of a chart without what is too small to read.
pub(crate) fn picture(
    mut c: Chart,
    theme: charts::Theme,
    shaper: &impl ed_text::Shaper,
) -> DisplayList {
    c.title = None;
    c.legend = None;
    c.table = None;
    for a in &mut c.axes {
        a.title = None;
        a.labels = charts::TickLabels::None;
    }
    for s in c.plots.iter_mut().flat_map(|p| &mut p.series) {
        s.labels = None;
        s.point_labels.clear();
        for m in s.marker.iter_mut() {
            m.size = Some(2.5);
        }
        if let Some(w) = &mut s.shape.line_width {
            *w = w.min(1.25);
        }
        let data = s.categories.iter_mut().chain([&mut s.values]);
        for d in data.chain(&mut s.sizes) {
            d.cells.truncate(MOST_POINTS);
        }
    }
    let options = charts::Options {
        theme,
        background: false,
        ..charts::Options::default()
    };
    charts::draw(&c, shaper, &options, PICTURE.0, PICTURE.1).list
}

impl SlidesView {
    pub(super) fn chart_command(
        &mut self,
        command: SlideChartCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            SlideChartCommand::Insert => self.open_kinds(None, w, cx),
            SlideChartCommand::Kind => {
                if let Some(c) = self.chosen_chart() {
                    self.open_kinds(Some(c), w, cx);
                }
            }
            SlideChartCommand::Numbers => {
                if self.charts.numbers.take().is_none() {
                    self.open_numbers(w, cx);
                }
            }
            SlideChartCommand::Show(..)
            | SlideChartCommand::Legend(_)
            | SlideChartCommand::Trend(_)
            | SlideChartCommand::SwitchRows
            | SlideChartCommand::Style(_)
            | SlideChartCommand::Colors(_) => self.chart_look(command, w, cx),
            SlideChartCommand::Parts => {
                self.open_numbers(w, cx);
                if let Some(n) = &self.charts.numbers {
                    let chart = n.chart;
                    n.sheet.update(cx, |s, cx| {
                        s.choose_chart(&chart, cx);
                        s.open_chart(cx);
                    });
                }
            }
        }
        cx.notify();
    }

    fn chosen_chart(&self) -> Option<Chart> {
        let part = self.editor.selected_chart()?.chart.as_ref()?;
        charts::read(&part.0).ok()
    }

    /// Whether the selected shape is a chart.
    pub(super) fn chart_chosen(&self) -> bool {
        self.editor.selected_chart().is_some()
    }

    // ---- The gallery ----

    fn open_kinds(&mut self, change: Option<Chart>, w: &mut Window, cx: &mut Context<Self>) {
        let now = change.as_ref().and_then(Kind::of);
        let group = now.and_then(|k| {
            let has = |g: &(&str, &[(Kind, &str)])| g.1.iter().any(|x| x.0 == k);
            KINDS.iter().position(has)
        });
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        self.charts.gallery = Some(Gallery {
            change,
            group: 0,
            tiles: Vec::new(),
            chosen: 0,
            focus,
        });
        self.show_kinds(group.unwrap_or(0));
        if let Some(g) = &mut self.charts.gallery {
            let at = g.tiles.iter().position(|t| Some(t.kind) == now);
            g.chosen = at.unwrap_or(0);
        }
    }

    fn show_kinds(&mut self, group: usize) {
        let theme = self.editor.chart_theme();
        let shaper = self.editor.shaper();
        let Some(g) = &mut self.charts.gallery else {
            return;
        };
        g.group = group % KINDS.len();
        g.chosen = 0;
        g.tiles = (KINDS[g.group].1.iter())
            .map(|(kind, name)| {
                let chart = match &g.change {
                    Some(c) => kind.apply(c, &SMALL),
                    None => kind.chart(&Table::from_rows(&kind.sample(), "Sheet1"), &SMALL),
                };
                Tile {
                    kind: *kind,
                    name,
                    picture: Rc::new(picture(chart, theme, shaper)),
                }
            })
            .collect();
    }

    fn move_kind(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(g) = &mut self.charts.gallery {
            let to = g.chosen as isize + by;
            if (0..g.tiles.len() as isize).contains(&to) {
                g.chosen = to as usize;
            }
            cx.notify();
        }
    }

    fn close_kinds(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.charts.gallery = None;
        w.focus(&self.focus, cx);
        cx.notify();
    }

    fn take_kind(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.charts.gallery.take() else {
            return;
        };
        w.focus(&self.focus, cx);
        let Some(kind) = g.tiles.get(g.chosen).map(|t| t.kind) else {
            return;
        };
        if let Some(old) = g.change {
            self.change_chart(|c| *c = kind.apply(&old, &LOOK), w, cx);
            return;
        }
        let (chart, data) = match begin(kind) {
            Ok(new) => new,
            Err(e) => {
                eprintln!("the numbers of the chart could not be written: {e}");
                return;
            }
        };
        let r = self.editor.insert_chart(&chart, data);
        let done = r.is_ok();
        self.report(r.map(|_| ()), w, cx);
        if done {
            self.open_numbers(w, cx);
        }
    }

    /// Changes the selected chart; its small sheet, if open, knows it too.
    pub(super) fn change_chart(
        &mut self,
        change: impl FnOnce(&mut Chart),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut chart) = self.chosen_chart() else {
            return;
        };
        change(&mut chart);
        let Some(shape) = self.editor.selected_chart() else {
            return;
        };
        let (id, data) = (shape.id, shape.chart_data.clone());
        let (Some(old), Some(slide)) = (&shape.chart, self.editor.current_slide()) else {
            return;
        };
        let new = match charts::update(&old.0, &chart) {
            Ok(xml) => ChartPart(Arc::from(xml.as_bytes())),
            Err(e) => {
                eprintln!("the chart could not be changed: {e}");
                return;
            }
        };
        let r = self.editor.set_chart(slide, id, new, data, None);
        self.report(r, w, cx);
        if self.charts.numbers.take().is_some() {
            self.open_numbers(w, cx);
        }
    }

    pub(super) fn render_kinds(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let g = self.charts.gallery.as_ref()?;
        let groups = KINDS.iter().enumerate().map(|(i, (name, _))| {
            div()
                .id(("chart-group", i))
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .when(i == g.group, |d| d.bg(rgb(theme::PRESSED)))
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.show_kinds(i);
                    cx.notify();
                }))
                .named(*name)
                .child(*name)
        });
        let tiles = g.tiles.iter().enumerate().map(|(i, t)| {
            let list = t.picture.clone();
            let view = cx.entity();
            let picture = canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    view.update(cx, |v, cx| {
                        let shaper = v.editor.shaper();
                        v.painter.paint(&list, bounds.origin, shaper, None, w, cx);
                    });
                },
            );
            div()
                .id(("chart-kind", i))
                .p_1()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if i == g.chosen {
                    theme::POWERPOINT
                } else {
                    theme::BORDER
                }))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_click(cx.listener(move |v, _, w, cx| {
                    if let Some(g) = &mut v.charts.gallery {
                        g.chosen = i;
                    }
                    v.take_kind(w, cx);
                }))
                .named(t.name)
                .child(picture.w(gpx(PICTURE.0)).h(gpx(PICTURE.1)))
                .child(
                    div()
                        .w(gpx(PICTURE.0))
                        .text_size(gpx(11.))
                        .text_center()
                        .truncate()
                        .child(t.name),
                )
        });
        let title = match g.change {
            Some(_) => "Change the kind of chart",
            None => "Insert a chart",
        };
        let card = div()
            .key_context(GALLERY)
            .track_focus(&g.focus)
            .on_action(cx.listener(|v, _: &KindLeft, _, cx| v.move_kind(-1, cx)))
            .on_action(cx.listener(|v, _: &KindRight, _, cx| v.move_kind(1, cx)))
            .on_action(cx.listener(|v, _: &KindUp, _, cx| v.move_kind(-(ACROSS as isize), cx)))
            .on_action(cx.listener(|v, _: &KindDown, _, cx| v.move_kind(ACROSS as isize, cx)))
            .on_action(cx.listener(|v, _: &KindGroup, _, cx| {
                let next = v.charts.gallery.as_ref().map_or(0, |g| g.group + 1);
                v.show_kinds(next);
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &KindOk, w, cx| v.take_kind(w, cx)))
            .on_action(cx.listener(|v, _: &KindClose, w, cx| v.close_kinds(w, cx)))
            .occlude()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .shadow_lg()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_size(gpx(15.)).child(title))
                    .child(
                        button("chart-kinds-close", "Cancel", false)
                            .on_click(cx.listener(|v, _, w, cx| v.close_kinds(w, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(div().w(gpx(100.)).flex_none().children(groups))
                    .child(
                        div()
                            .w(gpx((PICTURE.0 + 18.) * ACROSS as f32))
                            .h(gpx((PICTURE.1 + 34.) * 2.0))
                            .flex()
                            .flex_wrap()
                            .content_start()
                            .gap_2()
                            .children(tiles),
                    ),
            );
        Some(ed_ui::dialog::over_window(card, window))
    }

    // ---- The numbers ----

    /// Opens the small sheet for the selected chart.
    pub(super) fn open_numbers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.charts.problem = None;
        let (Some(slide), Some(shape)) =
            (self.editor.current_slide(), self.editor.selected_chart())
        else {
            return;
        };
        let id = shape.id;
        if (self.charts.numbers.as_ref()).is_some_and(|n| (n.slide, n.shape) == (slide, id)) {
            return;
        }
        self.charts.numbers = None;
        let Some(part) = shape.chart.clone() else {
            return;
        };
        let opened = match &shape.chart_data {
            Some(d) => ed_xlsx::open(&d.0).ok(),
            None => None,
        };
        let xml = String::from_utf8(part.0.to_vec()).ok();
        // Without its workbook the chart still has the numbers it shows.
        let book = opened.and_then(|(wb, file)| {
            let (book, chart) = Book::with_chart(wb, xml.as_deref()?)?;
            Some((book, chart, file))
        });
        let book = book.or_else(|| {
            let mut chart = charts::read(&part.0).ok()?;
            let rows = chart.take_apart("Sheet1")?;
            let file = XlsxFile::new().ok()?;
            let xml = charts::update(&part.0, &chart).ok()?;
            let (book, chart) = Book::with_chart(workbook(&rows), &xml)?;
            Some((book, chart, file))
        });
        let Some((book, chart, file)) = book else {
            self.charts.problem = Some("The numbers of this chart cannot be read.");
            return;
        };
        let version = book.version();
        let pane = cx.new(SheetPane::new);
        let sheet = pane.read(cx).view();
        sheet.update(cx, |s, cx| {
            s.set_book(book, cx);
            s.set_sheet(chart.sheet, cx);
        });
        w.focus(&sheet.read(cx).focus_handle(cx), cx);
        let watch = cx.observe(&sheet, |v: &mut Self, _, cx| v.numbers_changed(cx));
        self.charts.opened += 1;
        self.charts.numbers = Some(Numbers {
            slide,
            shape: id,
            pane,
            sheet,
            file,
            chart,
            version,
            shown: part,
            // Apart from the keys that typing merges by.
            merge: u64::MAX - self.charts.opened,
            _watch: watch,
        });
    }

    /// Shows on the slide what changed in the small sheet.
    fn numbers_changed(&mut self, cx: &mut Context<Self>) {
        let Some(n) = &mut self.charts.numbers else {
            return;
        };
        if n.sheet.read(cx).book().version() == n.version {
            return;
        }
        let hosted = &mut n.chart;
        n.sheet.update(cx, |s, cx| s.follow_table(hosted, cx));
        let sheet = n.sheet.read(cx);
        let book = sheet.book();
        n.version = book.version();
        let Some(chart) = book.hosted_chart(&n.chart) else {
            return;
        };
        let wb = book.without_chart(&n.chart);
        let data = match book.sheet_moves().is_empty() {
            true => n.file.save(&wb),
            false => ed_xlsx::save_new(&wb),
        };
        let (Ok(xml), Ok(data)) = (charts::update(&n.shown.0, &chart), data) else {
            eprintln!("the numbers of the chart could not be written");
            return;
        };
        n.shown = ChartPart(Arc::from(xml.as_bytes()));
        let data = Some(ChartPart(data.into()));
        let (slide, shape, part, merge) = (n.slide, n.shape, n.shown.clone(), n.merge);
        if let Err(e) = self.editor.set_chart(slide, shape, part, data, Some(merge)) {
            eprintln!("the chart could not be changed: {e}");
        }
        cx.notify();
    }

    /// Closes the small sheet when its chart is gone, or changed by
    /// something else such as an undo.
    pub(super) fn sync_numbers(&mut self) {
        let Some(n) = &self.charts.numbers else {
            return;
        };
        let slide = self.editor.presentation().slide(n.slide);
        let shape = slide.and_then(|s| s.find_shape(n.shape));
        let same = shape.is_some_and(|s| s.chart.as_ref() == Some(&n.shown));
        if !same || self.editor.current_slide() != Some(n.slide) {
            self.charts.numbers = None;
        }
    }

    pub(super) fn numbers_open(&self) -> bool {
        self.charts.numbers.is_some()
    }

    pub(super) fn render_numbers(&self, cx: &mut Context<Self>) -> Option<Div> {
        let bar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT));
        let base = div()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(theme::SURFACE))
            .border_t_1()
            .border_color(rgb(theme::BORDER));
        if let Some(problem) = self.charts.problem {
            let close =
                button("chart-problem", "OK", false).on_click(cx.listener(|v, _, _, cx| {
                    v.charts.problem = None;
                    cx.notify();
                }));
            return Some(base.child(bar.child(div().flex_1().child(problem)).child(close)));
        }
        let n = self.charts.numbers.as_ref()?;
        let act = |id: &'static str, label: &'static str, command, cx: &mut Context<Self>| {
            button(id, label, false)
                .on_click(cx.listener(move |v, _, w, cx| v.chart_command(command, w, cx)))
        };
        let bar = bar
            .child(div().flex_1().child("The numbers of the chart"))
            .child(act(
                "chart-kind",
                "Kind of Chart",
                SlideChartCommand::Kind,
                cx,
            ))
            .child(act(
                "chart-parts",
                "Titles, Axes and Series",
                SlideChartCommand::Parts,
                cx,
            ))
            .child(act("chart-close", "Close", SlideChartCommand::Numbers, cx));
        Some(
            // In a low window it is this that gives way, not the slide.
            base.h(gpx(260.))
                .flex_shrink(1.0)
                .min_h_0()
                .overflow_hidden()
                .child(bar)
                .child(div().flex_1().min_h_0().child(n.pane.clone())),
        )
    }
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
