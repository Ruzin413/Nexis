//! Drawing a table: what is behind it, the fills of its cells, the lines
//! between them and their text.

use ed_model::slides::{
    CellEdge, Fill, OPAQUE, Outline, Presentation, ShapeId, SlideCell, SlideId, SlideTable,
    TableLooks, TextLoc,
};
use ed_render::{Color, Item, PathCmd, Point, Rect};
use ed_text::Shaper;

use crate::fills;
use crate::form;
use crate::geom;
use crate::scene::{Renderer, markup_rgb};
use crate::table_look::owner;
use crate::text::{self, Request, Source, TextBox, color, px};

/// Which table, and where it is.
pub(crate) struct TableAt<'a> {
    pub pres: &'a Presentation,
    pub slide: SlideId,
    pub number: usize,
    pub shape: ShapeId,
    pub table: &'a SlideTable,
    pub frame: Rect,
}

#[derive(Clone, Debug, PartialEq)]
struct Edge {
    width: f32,
    color: Color,
    dash: Option<String>,
    double: bool,
}

impl Edge {
    fn of_style(e: CellEdge) -> Edge {
        Edge {
            width: px(e.width).max(0.75),
            color: ink(e.color),
            dash: None,
            double: e.double,
        }
    }

    fn draw(&self, from: Point, to: Point, out: &mut Vec<Item>) {
        if !self.double {
            let path = [PathCmd::MoveTo(from), PathCmd::LineTo(to)];
            let dash = self.dash.as_deref();
            form::line(&path, self.color, self.width, dash, Default::default(), out);
            return;
        }
        // Two lines with as much between them.
        let width = self.width / 3.0;
        let (dx, dy) = match from.x == to.x {
            true => (width, 0.0),
            false => (0.0, width),
        };
        for side in [-1.0, 1.0] {
            let moved = |p: Point| Point::new(p.x + dx * side, p.y + dy * side);
            out.push(Item::Line {
                from: moved(from),
                to: moved(to),
                width,
                color: self.color,
            });
        }
    }
}

fn ink((rgb, alpha): (u32, u32)) -> Color {
    fills::see_through(rgb, alpha as f32 / OPAQUE as f32)
}

impl TableAt<'_> {
    /// What cells say of the line between them; `Some(None)` is no line.
    fn own_edge(
        &self,
        sides: [Option<&Outline>; 2],
        styled: Option<CellEdge>,
    ) -> Option<Option<Edge>> {
        let of = |o: &Outline| -> Option<Edge> {
            let color = match &o.fill {
                Some(Fill::None) => return None,
                Some(Fill::Solid(c)) => {
                    let alpha = o.alpha.unwrap_or(OPAQUE) as f32 / OPAQUE as f32;
                    fills::see_through(self.pres.rgb(self.slide, c), alpha)
                }
                Some(Fill::Other(raw)) => color(markup_rgb(self.pres, self.slide, raw)?),
                None => ink(styled?.color),
            };
            let width = o.width.or(styled.map(|s| s.width)).unwrap_or(12_700);
            Some(Edge {
                width: px(width).max(0.75),
                color,
                dash: o.dash.clone().filter(|d| d != "solid"),
                double: false,
            })
        };
        let sides = sides.map(|s| s.map(of));
        match sides {
            [None, None] => None,
            [a, b] => Some(a.flatten().or(b.flatten())),
        }
    }

    fn cell(&self, r: usize, c: usize) -> Option<&SlideCell> {
        let (r, c) = owner(self.table, (r, c));
        self.table.cell(r, c)
    }

    /// The line above row `r` at column `c`.
    fn above(&self, looks: &TableLooks, r: usize, c: usize) -> Option<Edge> {
        let t = self.table;
        if r > 0 && t.cell(r, c).is_some_and(|x| x.v_merge) {
            return None;
        }
        let styled = looks.line_above(r, c);
        let before = r.checked_sub(1).and_then(|r| self.cell(r, c));
        let sides = [
            self.cell(r, c).and_then(|x| x.lines.top.as_ref()),
            before.and_then(|x| x.lines.bottom.as_ref()),
        ];
        self.own_edge(sides, styled)
            .unwrap_or(styled.map(Edge::of_style))
    }

    /// The line left of column `c` in row `r`.
    fn before(&self, looks: &TableLooks, r: usize, c: usize) -> Option<Edge> {
        let t = self.table;
        if c > 0 && t.cell(r, c).is_some_and(|x| x.h_merge) {
            return None;
        }
        let styled = looks.line_before(r, c);
        let before = c.checked_sub(1).and_then(|c| self.cell(r, c));
        let sides = [
            self.cell(r, c).and_then(|x| x.lines.left.as_ref()),
            before.and_then(|x| x.lines.right.as_ref()),
        ];
        self.own_edge(sides, styled)
            .unwrap_or(styled.map(Edge::of_style))
    }

    fn draw_lines(&self, looks: &TableLooks, xs: &[f32], ys: &[f32], out: &mut Vec<Item>) {
        let (rows, columns) = (self.table.rows.len(), self.table.columns.len());
        // By column, then by row.
        let down: Vec<Vec<Option<Edge>>> = (0..=columns)
            .map(|c| (0..rows).map(|r| self.before(looks, r, c)).collect())
            .collect();
        for (c, edges) in down.iter().enumerate() {
            for (edge, from, to) in runs(edges) {
                edge.draw(Point::new(xs[c], ys[from]), Point::new(xs[c], ys[to]), out);
            }
        }
        // Lines across reach over those they meet, so that corners are full.
        let half = |r: usize, c: usize| {
            let near = [r.checked_sub(1), Some(r)];
            let near = near.into_iter().flatten();
            let widths = near.filter_map(|r| Some(down[c].get(r)?.as_ref()?.width));
            widths.fold(0.0, f32::max) / 2.0
        };
        for r in 0..=rows {
            let edges: Vec<_> = (0..columns).map(|c| self.above(looks, r, c)).collect();
            for (edge, from, to) in runs(&edges) {
                let a = Point::new(xs[from] - half(r, from), ys[r]);
                let b = Point::new(xs[to] + half(r, to), ys[r]);
                edge.draw(a, b, out);
            }
        }
    }
}

/// Equal lines that follow each other, as one: where it starts and ends.
fn runs(edges: &[Option<Edge>]) -> Vec<(&Edge, usize, usize)> {
    let mut out: Vec<(&Edge, usize, usize)> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        let Some(e) = e else { continue };
        match out.last_mut() {
            Some((last, _, to)) if *to == i && *last == e => *to = i + 1,
            _ => out.push((e, i, i + 1)),
        }
    }
    out
}

/// Where parts begin and end, one after the other.
fn places(start: f32, sizes: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut at = start;
    let ends = sizes.map(|s| {
        at += s;
        at
    });
    std::iter::once(start).chain(ends).collect()
}

impl<S: Shaper> Renderer<S> {
    pub(crate) fn draw_table(
        &mut self,
        at: &TableAt<'_>,
        back: &mut Vec<Item>,
        words: &mut Vec<Item>,
    ) -> Vec<TextBox> {
        let (table, frame) = (at.table, at.frame);
        let looks = at.pres.table_looks(at.slide, table);
        let (rows, cols) = (table.rows.len(), table.columns.len());
        let xs = places(frame.x, table.columns.iter().map(|w| px(*w)));
        let wide = |c: usize, n: u32| xs[(c + n as usize).min(cols)] - xs[c];
        // Rows grow to fit their text.
        let mut heights: Vec<f32> = table.rows.iter().map(|r| px(r.height)).collect();
        let mut tall = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate().take(cols) {
                if cell.h_merge || cell.v_merge {
                    continue;
                }
                let high: f32 = heights[r];
                let f = Rect::new(xs[c], 0.0, wide(c, cell.grid_span), high);
                let tb = self.cell_text(at, &looks, (r, c), cell, f);
                if tb.turn != 0.0 {
                    continue;
                }
                let need = tb.height + self.margins(at, (r, c));
                match cell.row_span {
                    0 | 1 => heights[r] = heights[r].max(need),
                    n => tall.push((r, (r + n as usize).min(rows), need)),
                }
            }
        }
        for (from, to, need) in tall {
            let have: f32 = heights[from..to].iter().sum();
            heights[to - 1] += (need - have).max(0.0);
        }
        let ys = places(frame.y, heights.into_iter());
        let all = Rect::new(frame.x, frame.y, xs[cols] - frame.x, ys[rows] - frame.y);
        if let Some(Fill::Solid(c)) = looks.back() {
            let path = geom::rect(all);
            let detail = looks.back_detail();
            let drawn =
                detail.is_some_and(|d| fills::fill(at.pres, at.slide, &d, &path, true, all, back));
            if !drawn {
                back.push(Item::Rect {
                    rect: all,
                    color: color(at.pres.rgb(at.slide, &c)),
                });
            }
        }
        let mut boxes = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate().take(cols) {
                if cell.h_merge || cell.v_merge {
                    continue;
                }
                let h = ys[(r + cell.row_span as usize).min(rows)] - ys[r];
                let f = Rect::new(xs[c], ys[r], wide(c, cell.grid_span), h);
                let fill = match &cell.fill {
                    Some(Fill::Solid(own)) => Some(color(at.pres.rgb(at.slide, own))),
                    Some(Fill::None) => None,
                    Some(Fill::Other(raw)) => markup_rgb(at.pres, at.slide, raw).map(color),
                    None => looks.cell(r, c).fill.map(ink),
                };
                if let Some(color) = fill {
                    back.push(Item::Rect { rect: f, color });
                }
                let tb = self.cell_text(at, &looks, (r, c), cell, f);
                let mut own = Vec::new();
                text::paint(&self.shaper, &tb, &mut own);
                words.extend(tb.turned(own));
                boxes.push(tb);
            }
        }
        at.draw_lines(&looks, &xs, &ys, back);
        boxes
    }

    /// Above and below the text together.
    fn margins(&self, at: &TableAt<'_>, (r, c): (usize, usize)) -> f32 {
        let source = Source::Slide(TextLoc::cell(at.slide, at.shape, r, c));
        let props = source.body_props(at.pres);
        px(props.inset_top.unwrap_or(45_720) + props.inset_bottom.unwrap_or(45_720))
    }

    fn cell_text(
        &mut self,
        at: &TableAt<'_>,
        looks: &TableLooks,
        (r, c): (usize, usize),
        cell: &SlideCell,
        frame: Rect,
    ) -> TextBox {
        let look = looks.cell(r, c);
        let source = Source::Slide(TextLoc::cell(at.slide, at.shape, r, c));
        let turn = text::turn_of(&source.body_props(at.pres));
        let center = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        let mut tb = text::lay_out(
            &self.shaper,
            &mut self.fonts,
            at.pres,
            &Request {
                source,
                body: &cell.text,
                frame,
                number: at.number,
                color: look.text,
                bold: look.bold,
                italic: look.italic,
                turn: Some((turn, center)),
                scale: None,
            },
        );
        tb.frame = frame;
        tb.turn = turn;
        tb
    }
}
