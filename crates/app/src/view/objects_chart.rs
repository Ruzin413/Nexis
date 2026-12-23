//! Charts in a document: the window with the kinds, and the small sheet
//! with a chart's numbers under the page. The one for slides is
//! [`crate::deck::chart`].

use std::rc::Rc;
use std::sync::Arc;

use ed_grid::{Book, HostedChart, SheetView};
use ed_render::DisplayList;
use ed_slides::charts::{self, Chart, KINDS, Kind, Look, Table};
use ed_ui::controls::small_button;
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::theme;
use ed_xlsx::XlsxFile;
use gpui::{
    App, AppContext, Context, Div, Entity, FocusHandle, Focusable, KeyDownEvent, Subscription,
    WeakEntity, Window, canvas, div, prelude::*, px as gpx, rgb,
};

use super::DocumentView;
use crate::deck::chart::{PICTURE, SMALL, picture, workbook};
use crate::sheet::SheetPane;

/// As Word makes them.
const LOOK: Look = Look {
    text_size: 9.0,
    framed: true,
};
const ACROSS: usize = 4;

/// The small sheet under the page.
struct Numbers {
    pane: Entity<SheetPane>,
    sheet: Entity<SheetView>,
    file: XlsxFile,
    chart: HostedChart,
    /// The book's version that the page shows.
    version: u64,
    /// What this put on the page; anything else there came from an undo, or
    /// is another chart.
    shown: Arc<[u8]>,
    /// All changes while it is open are one undo step.
    merge: u64,
    _watch: Subscription,
}

#[derive(Default)]
pub(super) struct Charts {
    numbers: Option<Numbers>,
    /// Why the numbers cannot be shown.
    problem: Option<&'static str>,
    opened: u64,
}

struct Tile {
    kind: Kind,
    name: &'static str,
    picture: Rc<DisplayList>,
}

/// The pictures of a group of kinds, one of them chosen.
struct Kinds {
    view: WeakEntity<DocumentView>,
    /// The chart to draw as another kind; none for a new one.
    change: Option<Chart>,
    tiles: Vec<Tile>,
    chosen: usize,
    focus: FocusHandle,
}

impl Kinds {
    fn show(&mut self, group: usize, cx: &mut Context<Self>) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let view = view.read(cx);
        let Some(e) = view.word() else {
            return;
        };
        let theme = e.chart_theme();
        let one = |(kind, name): &(Kind, &'static str)| {
            let chart = match &self.change {
                Some(c) => kind.apply(c, &SMALL),
                None => kind.chart(&Table::from_rows(&kind.sample(), "Sheet1"), &SMALL),
            };
            Tile {
                kind: *kind,
                name,
                picture: Rc::new(picture(chart, theme, e.shaper())),
            }
        };
        let tiles = KINDS[group % KINDS.len()].1.iter().map(one).collect();
        self.tiles = tiles;
        self.chosen = 0;
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let by = match ev.keystroke.key.as_str() {
            "left" => -1,
            "right" => 1,
            "up" => -(ACROSS as isize),
            "down" => ACROSS as isize,
            _ => return,
        };
        cx.stop_propagation();
        if let Some(to) = self.chosen.checked_add_signed(by)
            && to < self.tiles.len()
        {
            self.chosen = to;
            cx.notify();
        }
    }
}

impl Render for Kinds {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.tiles.iter().enumerate().map(|(i, t)| {
            let (list, view) = (t.picture.clone(), self.view.clone());
            let picture = canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    let _ = view.update(cx, |v, cx| v.paint_kind(&list, bounds.origin, w, cx));
                },
            );
            let on = i == self.chosen;
            div()
                .id(("word-chart-kind", i))
                .flex_none()
                .w(gpx(PICTURE.0 + 14.))
                .p_1p5()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { theme::WORD } else { theme::BORDER }))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::WORD)))
                .child(
                    div()
                        .bg(rgb(theme::SURFACE))
                        .child(picture.w(gpx(PICTURE.0)).h(gpx(PICTURE.1))),
                )
                .child(
                    div()
                        .pt_1()
                        .h(gpx(34.))
                        .text_size(gpx(12.))
                        .line_height(gpx(15.))
                        .text_center()
                        .child(t.name),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.chosen = i;
                    w.focus(&this.focus, cx);
                    cx.notify();
                }))
        });
        div()
            .id("word-chart-kinds")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_wrap()
            .content_start()
            .gap_2()
            .flex_1()
            .min_w_0()
            .h(gpx(312.))
            .overflow_y_scroll()
            .children(tiles.collect::<Vec<_>>())
    }
}

/// A new chart with the numbers it begins with, and their workbook.
fn begin(kind: Kind) -> Result<(String, Vec<u8>), ed_xlsx::Error> {
    chart_with(kind, &kind.sample(), None)
}

/// The same with these numbers: names in the first column, the series
/// beside it, and their names in the first row.
pub(crate) fn chart_with(
    kind: Kind,
    rows: &[Vec<charts::Cell>],
    title: Option<&str>,
) -> Result<(String, Vec<u8>), ed_xlsx::Error> {
    let mut chart = kind.chart(&Table::from_rows(rows, "Sheet1"), &LOOK);
    // Without one, "Chart Title" stands there for the user to change.
    match title.map(str::trim) {
        None => {}
        Some("") => chart.title = None,
        Some(title) => {
            chart.title.get_or_insert_default().text = Some(charts::TextSource {
                formula: None,
                text: title.to_owned(),
            });
        }
    }
    let book = ed_xlsx::save_new(&workbook(rows))?;
    Ok((charts::write(&chart), book))
}

impl DocumentView {
    fn paint_kind(
        &mut self,
        list: &DisplayList,
        at: gpui::Point<gpui::Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) {
        if let super::Doc::Word(e) = &self.doc {
            self.painter.paint(list, at, e.shaper(), None, w, cx);
        }
    }

    /// The window with the kinds: for a new chart, or for the selected one.
    pub(super) fn chart_kinds(&mut self, new: bool, w: &mut Window, cx: &mut Context<Self>) {
        let change = match (new, self.word().and_then(|e| e.selected_chart())) {
            (true, _) => None,
            (false, Some((xml, _))) => match charts::read(xml) {
                Ok(c) => Some(c),
                Err(_) => return,
            },
            (false, None) => return,
        };
        let title = match new {
            true => "Insert a Chart",
            false => "Change the Kind of Chart",
        };
        let now = change.as_ref().and_then(Kind::of);
        let has = |k: Kind| move |g: &(&str, &[(Kind, &str)])| g.1.iter().any(|x| x.0 == k);
        let group = now.and_then(|k| KINDS.iter().position(has(k)));
        let group = group.unwrap_or(0);
        let this = cx.entity();
        // The pictures need the document, which is being changed here.
        w.defer(cx, move |w, cx| {
            let kinds = cx.new(|cx| {
                let mut kinds = Kinds {
                    view: this.downgrade(),
                    change,
                    tiles: Vec::new(),
                    chosen: 0,
                    focus: cx.focus_handle(),
                };
                kinds.show(group, cx);
                let at = kinds.tiles.iter().position(|t| Some(t.kind) == now);
                kinds.chosen = at.unwrap_or(0);
                kinds
            });
            let focus = kinds.read(cx).focus.clone();
            let (drawn, turned) = (kinds.clone(), kinds.clone());
            let names = KINDS.iter().map(|g| g.0);
            Dialog::new(title)
                .width(880.)
                .rows([Row::wides([
                    Input::list("group", names, group, 312.).width(128.),
                    Input::own(move |_, _, _| drawn.clone()),
                ])])
                .on_change(move |form, _, _, cx| {
                    let group = form.chosen("group").unwrap_or(0);
                    turned.update(cx, |k, cx| k.show(group, cx));
                })
                .on_ok(move |_, w, cx| {
                    let k = kinds.read(cx);
                    let Some(kind) = k.tiles.get(k.chosen).map(|t| t.kind) else {
                        return Ok(());
                    };
                    this.update(cx, |v, cx| v.take_kind(kind, new, w, cx))
                        .map_err(Into::into)
                })
                .open(w, cx);
            // The arrows choose a chart first; Tab goes to the list of kinds.
            w.focus(&focus, cx);
        });
    }

    fn take_kind(
        &mut self,
        kind: Kind,
        new: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        const FAILED: &str = "The chart could not be made.";
        if new {
            let (chart, book) = begin(kind).map_err(|_| FAILED)?;
            let mut done = false;
            self.word_edit(w, cx, |e| done = e.insert_chart(&chart, book));
            if !done {
                return Err("A chart cannot go here.");
            }
            // The dialog gives the page the keys when it closes.
            cx.defer_in(w, |v, w, cx| v.open_numbers(w, cx));
            return Ok(());
        }
        let Some((old, _)) = self.word().and_then(|e| e.selected_chart()) else {
            return Ok(());
        };
        let chart = charts::read(old).map_err(|_| FAILED)?;
        let chart = kind.apply(&chart, &LOOK);
        let xml = charts::update(old, &chart).map_err(|_| FAILED)?;
        let open = self.charts.numbers.take().is_some();
        self.word_edit(w, cx, |e| {
            e.set_chart(&xml, None, None);
        });
        if open {
            cx.defer_in(w, |v, w, cx| v.open_numbers(w, cx));
        }
        Ok(())
    }

    /// The small sheet comes and goes.
    pub(super) fn toggle_numbers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.charts.numbers.take().is_none() {
            return self.open_numbers(w, cx);
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }

    /// Titles, axes and series, in the pane that sheets have for them.
    pub(super) fn chart_parts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_numbers(w, cx);
        if let Some(n) = &self.charts.numbers {
            let chart = n.chart;
            n.sheet.update(cx, |s, cx| {
                s.choose_chart(&chart, cx);
                s.open_chart(cx);
            });
        }
    }

    /// Opens the small sheet for the selected chart.
    fn open_numbers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.charts.problem = None;
        cx.notify();
        let Some((part, data)) = self.word().and_then(|e| e.selected_chart()) else {
            return;
        };
        if (self.charts.numbers.as_ref()).is_some_and(|n| n.shown == *part) {
            return;
        }
        let part = part.clone();
        let opened = data.and_then(|d| ed_xlsx::open(d).ok());
        let xml = String::from_utf8(part.to_vec()).ok();
        // Without its workbook the chart still has the numbers it shows.
        let book = opened.and_then(|(wb, file)| {
            let (book, chart) = Book::with_chart(wb, xml.as_deref()?)?;
            Some((book, chart, file))
        });
        let book = book.or_else(|| {
            let mut chart = charts::read(&part).ok()?;
            let rows = chart.take_apart("Sheet1")?;
            let file = XlsxFile::new().ok()?;
            let xml = charts::update(&part, &chart).ok()?;
            let (book, chart) = Book::with_chart(workbook(&rows), &xml)?;
            Some((book, chart, file))
        });
        self.charts.numbers = None;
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
        let watch = cx.observe_in(&sheet, w, |v: &mut Self, _, w, cx| v.numbers_changed(w, cx));
        self.charts.opened += 1;
        self.charts.numbers = Some(Numbers {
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

    /// Shows on the page what changed in the small sheet.
    fn numbers_changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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
        let (Ok(xml), Ok(data)) = (charts::update(&n.shown, &chart), data) else {
            self.charts.problem = Some("The chart could not take these numbers.");
            return cx.notify();
        };
        n.shown = Arc::from(xml.as_bytes());
        let merge = n.merge;
        self.word_edit(w, cx, |e| {
            e.set_chart(&xml, Some(data), Some(merge));
        });
    }

    /// Closes the small sheet when its chart is no longer selected, or was
    /// changed by something else such as an undo.
    fn sync_numbers(&mut self) {
        let Some(n) = &self.charts.numbers else {
            return;
        };
        let chart = self.word().and_then(|e| e.selected_chart());
        if chart.is_none_or(|(c, _)| *c != n.shown) {
            self.charts.numbers = None;
        }
    }

    /// The small sheet, under the page.
    pub(super) fn render_numbers(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        self.sync_numbers();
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
            let close = small_button("word-chart-problem", "OK", false).on_click(cx.listener(
                |v, _, _, cx| {
                    v.charts.problem = None;
                    cx.notify();
                },
            ));
            return Some(base.child(bar.child(div().flex_1().child(problem)).child(close)));
        }
        let n = self.charts.numbers.as_ref()?;
        let kind = small_button("word-chart-kind", "Kind of Chart", false)
            .on_click(cx.listener(|v, _, w, cx| v.chart_kinds(false, w, cx)));
        let parts = small_button("word-chart-parts", "Titles, Axes and Series", false)
            .on_click(cx.listener(|v, _, w, cx| v.chart_parts(w, cx)));
        let close = small_button("word-chart-close", "Close", false)
            .on_click(cx.listener(|v, _, w, cx| v.toggle_numbers(w, cx)));
        let bar = bar
            .child(div().flex_1().child("The numbers of the chart"))
            .child(kind)
            .child(parts)
            .child(close);
        Some(
            // At least half of the room stays for the page.
            base.h(gpx(260.))
                .max_h(gpui::relative(0.5))
                .overflow_hidden()
                .child(bar)
                .child(div().flex_1().min_h_0().child(n.pane.clone())),
        )
    }
}
