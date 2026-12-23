//! Every kind of chart, drawn small with the user's own cells: the ones that
//! suit them best first. One click makes the chart, or changes one.

use std::rc::Rc;

use ed_chart::{Chart, KINDS, Kind, Look, SHEET_KINDS};
use ed_render::DisplayList;
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, IntoElement, KeyDownEvent, Pixels, Window,
    canvas, div, prelude::*, px, rgb,
};

use crate::charts::LOOK;
use crate::nav::{Dir, Rect};
use crate::view::{SheetEvent, SheetView, theme};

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
    /// 0 for the recommended ones, then those of [`groups`].
    group: usize,
    tiles: Vec<Tile>,
    chosen: usize,
    /// Why there is nothing to choose.
    problem: Option<String>,
}

fn groups() -> impl Iterator<Item = &'static (&'static str, &'static [(Kind, &'static str)])> {
    KINDS.iter().chain(&SHEET_KINDS)
}

/// The groups of the gallery.
pub fn chart_groups() -> impl Iterator<Item = &'static str> {
    std::iter::once("Recommended").chain(groups().map(|k| k.0))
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
            d.outer.iter_mut().for_each(|l| l.truncate(MOST_POINTS));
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
        self.show_chart_group(group, cx);
        cx.emit(SheetEvent::ChartGallery);
    }

    /// The gallery for a new chart, or for the one that is selected.
    pub fn open_charts(&mut self, group: usize, cx: &mut Context<Self>) {
        let chosen = self.drawings.picked;
        let chosen = chosen.filter(|i| self.book.chart(self.sheet, *i).is_some());
        self.open_chart_kinds(chosen, group, cx);
    }

    pub fn show_chart_group(&mut self, group: usize, cx: &mut Context<Self>) {
        let Some(mut g) = self.gallery.take() else {
            return;
        };
        let group = group.min(groups().count());
        let old = g.change.and_then(|i| self.book.chart(self.sheet, i));
        let kinds: Result<Vec<Kind>, String> = match group.checked_sub(1) {
            Some(i) => Ok(groups()
                .skip(i)
                .take(1)
                .flat_map(|g| g.1)
                .map(|k| k.0)
                .collect()),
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

    fn gallery_step(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(g) = &mut self.gallery else {
            return;
        };
        let last = g.tiles.len().saturating_sub(1);
        g.chosen = match dir {
            Dir::Left => g.chosen.saturating_sub(1),
            Dir::Right => (g.chosen + 1).min(last),
            Dir::Up => g.chosen.checked_sub(ACROSS).unwrap_or(g.chosen),
            Dir::Down if g.chosen + ACROSS <= last => g.chosen + ACROSS,
            Dir::Down => g.chosen,
        };
        cx.notify();
    }

    /// Takes a chart of the gallery, the marked one unless `which` says.
    fn gallery_choose(&mut self, which: Option<usize>, cx: &mut Context<Self>) {
        let Some(g) = self.gallery.take() else {
            return;
        };
        self.focus_next = Some(self.focus.clone());
        let Some(tile) = g.tiles.get(which.unwrap_or(g.chosen)) else {
            return self.done(cx);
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
                    self.choose(vec![index]);
                }
                self.done(cx);
            }
        }
    }

    /// The name of the open gallery and its place among [`chart_groups`].
    pub fn chart_gallery(&self) -> Option<(&'static str, usize)> {
        let g = self.gallery.as_ref()?;
        let name = match g.change {
            Some(_) => "Change Chart Type",
            None => "Insert Chart",
        };
        Some((name, g.group))
    }

    pub fn close_chart_gallery(&mut self, cx: &mut Context<Self>) {
        self.gallery = None;
        self.done(cx);
    }

    /// Takes the marked chart, or says why there is none.
    pub fn take_chart(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let problem = self.gallery.as_ref().and_then(|g| g.problem.clone());
        match problem {
            Some(problem) => Err(problem),
            None => {
                self.gallery_choose(None, cx);
                Ok(())
            }
        }
    }

    /// The charts of the group shown. A click takes one and calls `taken`;
    /// the arrow keys move the mark while `focus` has the keyboard.
    pub fn chart_tiles(
        &self,
        focus: &FocusHandle,
        taken: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(g) = &self.gallery else {
            return div().into_any_element();
        };
        let (view, taken) = (cx.entity(), Rc::new(taken));
        let tiles = g.tiles.iter().enumerate().map(|(i, t)| {
            let on = i == g.chosen;
            let (view, taken) = (view.clone(), taken.clone());
            div()
                .id(("chart-kind", i))
                .flex_none()
                .w(px(PICTURE.0 + 14.0))
                .p_1p5()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { theme::EXCEL } else { theme::BORDER }))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::EXCEL)))
                .child(
                    div()
                        .bg(rgb(theme::SURFACE))
                        .child(self.picture(t.picture.clone())),
                )
                .child(
                    div()
                        .pt_1()
                        .h(px(34.))
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .text_center()
                        .child(t.name),
                )
                .on_click(move |_, window, cx| {
                    view.update(cx, |v, cx| {
                        v.gallery_choose(Some(i), cx);
                    });
                    taken(window, cx);
                })
        });
        let tiles: Vec<_> = tiles.collect();
        let problem = g.problem.clone().map(|p| div().p_2().child(p));
        div()
            .id("chart-kinds")
            .track_focus(focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                let dir = match e.keystroke.key.as_str() {
                    "up" => Dir::Up,
                    "down" => Dir::Down,
                    "left" => Dir::Left,
                    "right" => Dir::Right,
                    _ => return,
                };
                cx.stop_propagation();
                v.gallery_step(dir, cx);
            }))
            .flex()
            .flex_wrap()
            .content_start()
            .gap_2()
            .flex_1()
            .min_w_0()
            .h(px(312.))
            .overflow_y_scroll()
            .children(problem)
            .children(tiles)
            .into_any_element()
    }

    /// A display list as an element of its own.
    fn picture(&self, list: Option<Rc<DisplayList>>) -> impl IntoElement + use<> {
        let painter = self.drawings.painter.clone();
        let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            if let (Some(list), Some(painter)) = (&list, &painter) {
                painter.borrow_mut().paint(list, b.origin, window, cx);
            }
        };
        canvas(|_, _, _| (), paint)
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
    }
}
