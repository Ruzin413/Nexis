//! The slide sorter: every slide small, in rows, to select, drag to another
//! place and delete.

use ed_model::slides::SlideId;
use ed_render::{Color, Item, Point, Rect};
use ed_text::Shaper;
use gpui::{Context, MouseDownEvent, MouseMoveEvent, Window};

use super::{ACCENT, DRAG_START, Layers, SlidesView, canvas_color, edge_color, number_color};

const CELL: f32 = 224.0;
const GAP_X: f32 = 28.0;
const GAP_Y: f32 = 40.0;
const PAD: f32 = 28.0;

/// Where the small slides are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub columns: usize,
    pub cell_h: f32,
    left: f32,
}

impl Cells {
    pub fn new(width: f32, slide_w: f32, slide_h: f32) -> Cells {
        let room = (width - 2.0 * PAD + GAP_X).max(0.0);
        let columns = ((room / (CELL + GAP_X)) as usize).max(1);
        let used = columns as f32 * (CELL + GAP_X) - GAP_X;
        Cells {
            columns,
            cell_h: CELL * slide_h / slide_w.max(1.0),
            left: ((width - used) / 2.0).max(PAD),
        }
    }

    fn stride_y(&self) -> f32 {
        self.cell_h + GAP_Y
    }

    pub fn cell(&self, i: usize, scroll: f32) -> Rect {
        let (row, column) = (i / self.columns, i % self.columns);
        Rect::new(
            self.left + column as f32 * (CELL + GAP_X),
            PAD + row as f32 * self.stride_y() - scroll,
            CELL,
            self.cell_h,
        )
    }

    pub fn at(&self, p: Point, scroll: f32, count: usize) -> Option<usize> {
        let row = ((p.y + scroll - PAD) / self.stride_y()).floor();
        let column = ((p.x - self.left) / (CELL + GAP_X)).floor();
        if row < 0.0 || column < 0.0 || column as usize >= self.columns {
            return None;
        }
        let i = row as usize * self.columns + column as usize;
        (i < count && self.cell(i, scroll).contains(p)).then_some(i)
    }

    /// The gap a slide dropped at `p` goes to, 0 to `count`.
    pub fn gap_at(&self, p: Point, scroll: f32, count: usize) -> usize {
        let row = ((p.y + scroll - PAD + GAP_Y / 2.0) / self.stride_y()).floor();
        let column = ((p.x - self.left + GAP_X / 2.0) / (CELL + GAP_X)).round();
        let column = (column.max(0.0) as usize).min(self.columns);
        (row.max(0.0) as usize * self.columns + column).min(count)
    }

    pub fn height(&self, count: usize) -> f32 {
        2.0 * PAD + count.div_ceil(self.columns) as f32 * self.stride_y()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sorter {
    scroll: f32,
    selected: Vec<SlideId>,
    /// Where a Shift selection starts.
    anchor: usize,
    cells: Option<Cells>,
    height: f32,
    press: Option<Drag>,
    /// The slide last brought into view.
    followed: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    from: Point,
    on: usize,
    dragging: bool,
    gap: usize,
    /// Several slides were selected and one of them pressed: only that one
    /// stays selected if there is no drag.
    narrow: bool,
}

impl Sorter {
    pub fn scroll_by(&mut self, dy: f32, count: usize) {
        let all = self.cells.map_or(0.0, |c| c.height(count));
        self.scroll = (self.scroll + dy).clamp(0.0, (all - self.height).max(0.0));
    }
}

impl SlidesView {
    pub(super) fn toggle_sorter(&mut self) {
        self.sorter = match self.sorter {
            Some(_) => None,
            None => {
                self.editor.select_shapes(Vec::new());
                Some(Sorter {
                    selected: self.editor.current_slide().into_iter().collect(),
                    anchor: self.editor.current(),
                    ..Sorter::default()
                })
            }
        };
        self.press = None;
        self.followed = None;
    }

    /// The slides chosen in the sorter that are still there.
    pub(super) fn sorted(&self) -> Vec<SlideId> {
        let pres = self.editor.presentation();
        let chosen = self.sorter.iter().flat_map(|s| &s.selected);
        chosen
            .copied()
            .filter(|id| pres.slide(*id).is_some())
            .collect()
    }

    pub(super) fn sorter_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let p = self.local(ev.position);
        let count = self.editor.slide_count();
        let ids = self.editor.presentation().slide_ids().to_vec();
        let Some(s) = &mut self.sorter else { return };
        let Some(i) = s.cells.and_then(|c| c.at(p, s.scroll, count)) else {
            if !ev.modifiers.control && !ev.modifiers.shift {
                s.selected.clear();
            }
            cx.notify();
            return;
        };
        if ev.click_count >= 2 {
            self.editor.go_to(i);
            self.toggle_sorter();
            cx.notify();
            return;
        }
        let was = s.selected.contains(&ids[i]);
        let mut narrow = false;
        if ev.modifiers.shift {
            let (a, b) = (s.anchor.min(i), s.anchor.max(i).min(count - 1));
            s.selected = ids[a.min(b)..=b].to_vec();
        } else if ev.modifiers.control {
            if was {
                s.selected.retain(|x| *x != ids[i]);
            } else {
                s.selected.push(ids[i]);
            }
            s.anchor = i;
        } else {
            narrow = was;
            if !was {
                s.selected = vec![ids[i]];
            }
            s.anchor = i;
        }
        s.press = Some(Drag {
            from: p,
            on: i,
            dragging: false,
            gap: i,
            narrow,
        });
        s.followed = Some(i);
        self.editor.go_to(i);
        cx.notify();
    }

    pub(super) fn sorter_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let p = self.local(ev.position);
        let count = self.editor.slide_count();
        let Some(s) = &mut self.sorter else { return };
        let (Some(mut d), Some(cells)) = (s.press, s.cells) else {
            return;
        };
        if ev.pressed_button != Some(gpui::MouseButton::Left) {
            s.press = None;
            cx.notify();
            return;
        }
        if !d.dragging && (p.x - d.from.x).hypot(p.y - d.from.y) < DRAG_START {
            return;
        }
        // Near an edge the rows move.
        if p.y < 24.0 {
            s.scroll_by(-14.0, count);
        } else if p.y > s.height - 24.0 {
            s.scroll_by(14.0, count);
        }
        d.dragging = true;
        d.gap = cells.gap_at(p, s.scroll, count);
        s.press = Some(d);
        cx.notify();
    }

    pub(super) fn sorter_up(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.sorter.as_mut().and_then(|s| s.press.take()) else {
            return;
        };
        let r = if d.dragging {
            let ids = self.sorted();
            self.editor.move_slides(&ids, d.gap)
        } else {
            if d.narrow
                && let Some(s) = &mut self.sorter
            {
                let id = self.editor.presentation().slide_ids().get(d.on).copied();
                s.selected = id.into_iter().collect();
            }
            Ok(())
        };
        self.report(r, w, cx);
    }

    /// The arrow keys: `by` slides on, or whole rows.
    pub(super) fn sorter_step(&mut self, by: isize, rows: bool, extend: bool) {
        let count = self.editor.slide_count();
        let now = self.editor.current() as isize;
        let ids = self.editor.presentation().slide_ids().to_vec();
        let Some(s) = &mut self.sorter else { return };
        let columns = s.cells.map_or(1, |c| c.columns) as isize;
        let by = if rows { by * columns } else { by };
        let to = now.saturating_add(by).clamp(0, count as isize - 1).max(0) as usize;
        if count == 0 {
            return;
        }
        if extend {
            let anchor = s.anchor.min(count - 1);
            s.selected = ids[anchor.min(to)..=anchor.max(to)].to_vec();
        } else {
            s.anchor = to;
            s.selected = vec![ids[to]];
        }
        self.editor.go_to(to);
    }

    pub(super) fn sorter_select_all(&mut self) {
        let ids = self.editor.presentation().slide_ids().to_vec();
        if let Some(s) = &mut self.sorter {
            s.selected = ids;
        }
    }

    pub(super) fn sorter_delete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ids = self.sorted();
        let r = self.editor.delete_slides(&ids);
        if let Some(s) = &mut self.sorter {
            s.selected = self.editor.current_slide().into_iter().collect();
            s.anchor = self.editor.current();
        }
        self.report(r, w, cx);
    }

    pub(super) fn build_sorter(&mut self, w: f32, h: f32) -> Layers {
        let (sw, sh) = self.editor.slide_size();
        let count = self.editor.slide_count();
        let current = self.editor.current();
        let cells = Cells::new(w, sw, sh);
        let Some(s) = &mut self.sorter else {
            return Layers::of(Vec::new());
        };
        s.cells = Some(cells);
        s.height = h;
        if s.followed != Some(current) {
            s.followed = Some(current);
            let r = cells.cell(current, s.scroll);
            if r.y < PAD {
                s.scroll += r.y - PAD;
            } else if r.y + r.h + GAP_Y > h {
                s.scroll += r.y + r.h + GAP_Y - h;
            }
        }
        s.scroll_by(0.0, count);
        let (scroll, press) = (s.scroll, s.press);
        let selected = s.selected.clone();
        let mut layers = Layers::of(vec![Item::Rect {
            rect: Rect::new(0.0, 0.0, w, h),
            color: canvas_color(),
        }]);
        let ids = self.editor.presentation().slide_ids().to_vec();
        let first = ((scroll - PAD) / cells.stride_y()).max(0.0) as usize * cells.columns;
        for (i, id) in ids.iter().enumerate().skip(first) {
            let r = cells.cell(i, scroll);
            if r.y > h {
                break;
            }
            let on = selected.contains(id);
            let edge = if on { 3.0 } else { 1.0 };
            layers.open().push(Item::Rect {
                rect: Rect::new(r.x - edge, r.y - edge, r.w + 2.0 * edge, r.h + 2.0 * edge),
                color: if on { ACCENT } else { edge_color() },
            });
            let at = Point::new(r.x, r.y);
            layers.clipped(r, self.editor.slide_list(i, CELL / sw, at, false));
            let hidden = self.editor.is_hidden(i);
            if hidden {
                layers.open().push(Item::Rect {
                    rect: r,
                    color: Color(0xFFFFFF99),
                });
            }
            let label = match hidden {
                true => format!("{} (hidden)", i + 1),
                false => (i + 1).to_string(),
            };
            let shaped = self.editor.shaper().shape(&label, 12.0);
            layers.open().push(Item::Glyphs {
                origin: Point::new(r.x + 2.0, r.y + r.h + 17.0),
                size: 12.0,
                color: if on { ACCENT } else { number_color() },
                glyphs: shaped.glyphs,
            });
        }
        if let Some(Drag {
            dragging: true,
            gap,
            ..
        }) = press
        {
            // At the end of a row rather than before the next one.
            let r = match gap {
                0 => cells.cell(0, scroll),
                n if n % cells.columns == 0 || n == count => {
                    let r = cells.cell(n - 1, scroll);
                    Rect::new(r.x + r.w + GAP_X, r.y, r.w, r.h)
                }
                n => cells.cell(n, scroll),
            };
            layers.open().push(Item::Rect {
                rect: Rect::new(r.x - GAP_X / 2.0 - 1.5, r.y - 4.0, 3.0, r.h + 8.0),
                color: ACCENT,
            });
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_are_in_rows_and_gaps_are_between_them() {
        // Room for 4 columns of 224 with 28 between: 980 wide, 1036 with
        // the edges.
        let c = Cells::new(1040.0, 1280.0, 720.0);
        assert_eq!((c.columns, c.cell_h), (4, 126.0));
        let r = c.cell(5, 0.0);
        assert_eq!((r.y, c.cell(4, 0.0).y), (28.0 + 166.0, 28.0 + 166.0));
        let mid = Point::new(r.x + r.w / 2.0 - 5.0, r.y + 50.0);
        assert_eq!(c.at(mid, 0.0, 9), Some(5));
        assert_eq!(c.at(mid, 0.0, 5), None);
        assert_eq!(c.at(mid, 166.0, 13), Some(9));
        assert_eq!(c.gap_at(mid, 0.0, 9), 5);
        assert_eq!(c.gap_at(Point::new(r.x + r.w - 5.0, r.y), 0.0, 9), 6);
        // Past the last one, and before the first.
        assert_eq!(c.gap_at(Point::new(1000.0, 5000.0), 0.0, 9), 9);
        assert_eq!(c.gap_at(Point::new(0.0, 0.0), 0.0, 9), 0);
        // A narrow window still has a column.
        assert_eq!(Cells::new(50.0, 1280.0, 720.0).columns, 1);
    }
}
