//! Every kind of chart, drawn small with the user's own cells: the ones that
//! suit them best first. One click makes the chart, or changes one.

use std::rc::Rc;

use ed_chart::{Chart, KINDS, Kind, Look};
use ed_render::DisplayList;
use gpui::{Bounds, Context, IntoElement, Pixels, Window, canvas, div, prelude::*, px, rgb};

use crate::charts::LOOK;
use crate::nav::{Dir, Rect};
use crate::view::{SheetView, theme};

/// A picture's size, and pictures in a row.
const PICTURE: (f32, f32) = (150.0, 96.0);
const ACROSS: usize = 4;
/// Points each picture shows of a series; more cannot be told apart.
const MOST_POINTS: usize = 200;
const SMALL: Look = Look {
    text_size: 5.0,
    framed: false,
};

struct Tile {
    kind: Kind,
    name: &'static str,
    picture: Option<Rc<DisplayList>>,
}

pub(crate) struct Gallery {
    /// The chart to change, or `None` to make one of `cells`.
    change: Option<usize>,
    cells: Rect,
    /// 0 for the recommended ones, then the groups of [`KINDS`].
    group: usize,
    tiles: Vec<Tile>,
    chosen: usize,
    /// Why there is nothing to choose.
    problem: Option<String>,
}

/// The groups by their place in the gallery.
fn group_name(group: usize) -> &'static str {
    match group.checked_sub(1) {
        None => "Recommended",
        Some(i) => KINDS.get(i).map_or("", |k| k.0),
    }
}

/// Without what is too small to read.
fn bare(mut c: Chart) -> Chart {
    c.title = None;
    c.legend = None;
    c.table = None;
    for a in &mut c.axes {
        a.title = None;
        a.labels = ed_chart::TickLabels::None;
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
    c
}

impl SheetView {
    /// Opens the gallery of charts at one of its groups: 0 for the
    /// recommended ones. `change` is the chart to draw as another kind;
    /// without it the selected cells become a new one.
    pub fn open_chart_kinds(
        &mut self,
        change: Option<usize>,
        group: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        self.close_panels();
        self.message = None;
        self.gallery = Some(Gallery {
            change,
            cells: self.rect(),
            group: 0,
            tiles: Vec::new(),
            chosen: 0,
            problem: None,
        });
        self.focus_next = Some(self.focus.clone());
        self.show_group(group, cx);
    }

    /// The gallery for a new chart, or for the one that is selected.
    pub fn open_charts(&mut self, group: usize, cx: &mut Context<Self>) {
        let chosen = self.drawings.picked;
        let chosen = chosen.filter(|i| self.book.chart(self.sheet, *i).is_some());
        self.open_chart_kinds(chosen, group, cx);
    }

    fn show_group(&mut self, group: usize, cx: &mut Context<Self>) {
        let Some(mut g) = self.gallery.take() else {
            return;
        };
        let group = group.min(KINDS.len());
        let old = g.change.and_then(|i| self.book.chart(self.sheet, i));
        let kinds: Result<Vec<Kind>, String> = match group.checked_sub(1) {
            Some(i) => Ok(KINDS[i].1.iter().map(|k| k.0).collect()),
            None => {
                let used = g
                    .change
                    .and_then(|i| self.book.chart_cells_used(self.sheet, i));
                let (sheet, cells) = used.unwrap_or((self.sheet, g.cells));
                self.book.recommended_charts(sheet, cells)
            }
        };
        g.problem = None;
        let kinds = kinds.unwrap_or_else(|e| {
            g.problem = Some(e);
            Vec::new()
        });
        let painter = self.drawings.painter.clone();
        let mut tiles = Vec::new();
        for kind in kinds {
            let chart = match &old {
                Some(c) => Ok(kind.apply(c, &SMALL)),
                None => self.book.chart_from(self.sheet, g.cells, kind, &SMALL),
            };
            let chart = match chart {
                Ok(c) => bare(c),
                Err(e) => {
                    g.problem = Some(e);
                    break;
                }
            };
            let draw = |p| Rc::new(self.draw_chart(&chart, p, PICTURE.0, PICTURE.1));
            tiles.push(Tile {
                kind,
                name: kind.name(),
                picture: painter.as_ref().map(draw),
            });
        }
        let now = old.as_ref().and_then(|c| Kind::of(c));
        g.chosen = tiles.iter().position(|t| Some(t.kind) == now).unwrap_or(0);
        (g.group, g.tiles) = (group, tiles);
        self.gallery = Some(g);
        self.done(cx);
    }

    /// An arrow key in the gallery. False when it is not open.
    pub(crate) fn gallery_step(&mut self, dir: Dir, ctrl: bool, cx: &mut Context<Self>) -> bool {
        let Some(g) = &mut self.gallery else {
            return false;
        };
        if ctrl {
            let group = match dir {
                Dir::Up | Dir::Left => g.group.saturating_sub(1),
                Dir::Down | Dir::Right => g.group + 1,
            };
            self.show_group(group, cx);
            return true;
        }
        let last = g.tiles.len().saturating_sub(1);
        g.chosen = match dir {
            Dir::Left => g.chosen.saturating_sub(1),
            Dir::Right => (g.chosen + 1).min(last),
            Dir::Up => g.chosen.checked_sub(ACROSS).unwrap_or(g.chosen),
            Dir::Down if g.chosen + ACROSS <= last => g.chosen + ACROSS,
            Dir::Down => g.chosen,
        };
        cx.notify();
        true
    }

    /// Takes a chart of the gallery, the marked one unless `which` says.
    /// False when it is not open.
    pub(crate) fn gallery_choose(&mut self, which: Option<usize>, cx: &mut Context<Self>) -> bool {
        let Some(g) = self.gallery.take() else {
            return false;
        };
        let Some(tile) = g.tiles.get(which.unwrap_or(g.chosen)) else {
            self.done(cx);
            return true;
        };
        match g.change {
            None => self.insert_chart(tile.kind, cx),
            Some(index) => {
                if let Some(c) = self.book.chart(self.sheet, index) {
                    let new = tile.kind.apply(&c, &LOOK);
                    let done = self
                        .book
                        .change_chart(self.sheet, index, "Change type", new);
                    self.message = done.err();
                    self.after_book_change(cx);
                    self.drawings.picked = Some(index);
                }
                self.done(cx);
            }
        }
        true
    }

    pub(crate) fn render_gallery(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let g = self.gallery.as_ref()?;
        let groups = (0..=KINDS.len()).map(|i| {
            div()
                .id(("chart-group", i))
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .when(i == g.group, |d| d.bg(rgb(theme::HEADER_ACTIVE)))
                .hover(|s| s.bg(rgb(theme::RIBBON)))
                .child(group_name(i))
                .on_click(cx.listener(move |v, _, _, cx| v.show_group(i, cx)))
        });
        let groups: Vec<_> = groups.collect();
        let tiles = g.tiles.iter().enumerate().map(|(i, t)| {
            let on = i == g.chosen;
            div()
                .id(("chart-kind", i))
                .w(px(PICTURE.0 + 14.0))
                .p_1p5()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { theme::EXCEL } else { theme::BORDER }))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::EXCEL)))
                .child(self.picture(t.picture.clone()))
                .child(
                    div()
                        .pt_1()
                        .h(px(34.))
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .text_center()
                        .child(t.name),
                )
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.gallery_choose(Some(i), cx);
                }))
        });
        let tiles: Vec<_> = tiles.collect();
        let title = match g.change {
            Some(_) => "Draw this chart as",
            None => "Insert a chart",
        };
        let hint = match (&g.problem, g.change) {
            (Some(problem), _) => problem.clone(),
            (None, None) => format!("From {}", g.cells.name()),
            (None, Some(_)) => String::new(),
        };
        Some(
            div()
                .absolute()
                .top(px(48.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("chart-gallery")
                        .occlude()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .shadow_lg()
                        .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                            v.gallery = None;
                            v.done(cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(div().text_color(rgb(theme::MUTED)).child(hint)),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_none()
                                        .w(px(112.))
                                        .children(groups),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .content_start()
                                        .gap_2()
                                        .w(px((PICTURE.0 + 22.0) * ACROSS as f32))
                                        .h(px(300.))
                                        .children(tiles),
                                ),
                        ),
                ),
        )
    }

    /// A display list as an element of its own.
    fn picture(&self, list: Option<Rc<DisplayList>>) -> impl IntoElement + use<> {
        let painter = self.drawings.painter.clone();
        let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut gpui::App| {
            if let (Some(list), Some(painter)) = (&list, &painter) {
                painter.borrow_mut().paint(list, b.origin, window, cx);
            }
        };
        canvas(|_, _, _| (), paint)
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
    }
}
