//! The margin beside the headings with the groups of rows and columns: bars
//! along them, boxes that fold them and numbers for whole levels.

use ed_model::sheet::{LineGroup, OutlineAxis};
use ed_model::sheet_ops::{Axis, OutlineChange};
use gpui::{BorderStyle, Bounds, Context, Pixels, SharedString, Window, point, px, quad, size};

use crate::form::{Control, Dialog, Row, choice, chosen};
use crate::paint::{Draw, Layout, color, plain_line, rect_quad};
use crate::view::{Button, HEADER_H, SheetView, short_message, theme};

/// Room for one level.
const STEP: f32 = 15.0;
const BOX: f32 = 11.0;

/// The groups of the sheet in front, found once after each change.
#[derive(Default)]
pub(crate) struct Groups {
    /// The last message that was no complaint.
    pub(crate) told: Option<String>,
    of: Option<(usize, u64)>,
    rows: Vec<Vec<LineGroup>>,
    cols: Vec<Vec<LineGroup>>,
}

fn is_rows(axis: Axis) -> bool {
    matches!(axis, Axis::Rows)
}

impl SheetView {
    /// Says how something went, in the line where complaints stand too.
    pub(crate) fn say_done(&mut self, text: impl Into<String>) {
        self.groups.told = Some(text.into());
        self.message.clone_from(&self.groups.told);
    }

    fn axis_of(&self, axis: Axis) -> Option<&OutlineAxis> {
        let outline = self.book.outline(self.sheet)?;
        Some(match axis {
            Axis::Rows => &outline.rows,
            Axis::Cols => &outline.cols,
        })
    }

    /// The width and height of the margin; brings the groups up to date.
    pub(crate) fn outline_room(&mut self) -> (f32, f32) {
        let now = (self.sheet, self.book.version());
        if self.groups.of != Some(now) {
            let (rows, cols) = self
                .book
                .outline(self.sheet)
                .map(|o| (o.rows.groups(), o.cols.groups()))
                .unwrap_or_default();
            self.groups = Groups {
                told: self.groups.told.take(),
                of: Some(now),
                rows,
                cols,
            };
        }
        let room = |levels: &[Vec<LineGroup>]| match levels.len() {
            0 => 0.0,
            n => (n + 1) as f32 * STEP + 3.0,
        };
        (room(&self.groups.rows), room(&self.groups.cols))
    }

    /// Runs over the groups with a part or their box in sight.
    fn each_group(&self, l: &Layout, axis: Axis, mut f: impl FnMut(LineGroup, &[(u32, f32, f32)])) {
        let (lines, fixed, levels) = match axis {
            Axis::Rows => (&l.rows, l.fixed.1, &self.groups.rows),
            Axis::Cols => (&l.cols, l.fixed.0, &self.groups.cols),
        };
        for part in [&lines[..fixed], &lines[fixed..]] {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                continue;
            };
            for list in levels {
                let from = list.partition_point(|g| g.last + 1 < first.0);
                let seen = list[from..].iter().take_while(|g| g.first <= last.0 + 1);
                seen.for_each(|g| f(*g, part));
            }
        }
    }

    pub(crate) fn group_buttons(&self, l: &Layout, out: &mut Vec<(Button, Bounds<Pixels>)>) {
        for (axis, room) in [(Axis::Rows, l.gutter.0), (Axis::Cols, l.gutter.1)] {
            let Some(o) = self.axis_of(axis).filter(|_| room > 0.0) else {
                continue;
            };
            let rows = is_rows(axis);
            // `along` the lines, `across` the levels.
            let place = |along: f32, across: f32| {
                let (x, y) = if rows {
                    (across, along)
                } else {
                    (along, across)
                };
                l.abs(x, y, BOX, BOX)
            };
            let across = |level: u8| f32::from(level - 1) * STEP + 4.0;
            self.each_group(l, axis, |group, part| {
                let Some(line) = o.button(group) else { return };
                if let Ok(i) = part.binary_search_by_key(&line, |p| p.0) {
                    let (_, start, long) = part[i];
                    let along = start + ((long - BOX) / 2.0).max(0.0);
                    out.push((
                        Button::Group { axis, group },
                        place(along, across(group.level)),
                    ));
                }
            });
            let head = match rows {
                true => l.header_h - HEADER_H + (HEADER_H - BOX) / 2.0,
                false => l.header_w - BOX - 3.0,
            };
            for level in 1..=o.depth() + 1 {
                out.push((Button::Level { axis, level }, place(head, across(level))));
            }
        }
    }

    /// The margin, over the headings.
    pub(crate) fn draw_groups(&self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let all = l.bounds;
        let line = color(theme::HEADER_TEXT);
        for (axis, room) in [(Axis::Rows, l.gutter.0), (Axis::Cols, l.gutter.1)] {
            if room == 0.0 {
                continue;
            }
            let rows = is_rows(axis);
            let area = |along: f32, across: f32, long: f32, wide: f32| match rows {
                true => l.abs(across, along, wide, long),
                false => l.abs(along, across, long, wide),
            };
            let head = if rows { l.header_h } else { l.header_w };
            let end = f32::from(match rows {
                true => l.bounds.size.height,
                false => l.bounds.size.width,
            });
            rect_quad(d, area(0.0, 0.0, end, room), color(theme::RIBBON), all);
            let edge = area(0.0, room - 1.0, end, 1.0);
            rect_quad(d, edge, color(theme::BORDER), all);
            let after = self.axis_of(axis).is_none_or(|o| o.after);
            self.each_group(l, axis, |g, part| {
                let from = part.partition_point(|p| p.0 < g.first);
                let to = part.partition_point(|p| p.0 <= g.last);
                if from >= to {
                    return;
                }
                let (start, stop) = (part[from].1, part[to - 1].1 + part[to - 1].2);
                let across = f32::from(g.level - 1) * STEP + 4.0 + BOX / 2.0;
                let clip = area(head, 0.0, end, room);
                let bar = area(start + 3.0, across, stop - start - 3.0, 1.0);
                rect_quad(d, bar, line, clip);
                // The short end, away from the box.
                let hook = match after {
                    true => (part[from].0 == g.first).then_some(start + 3.0),
                    false => (part[to - 1].0 == g.last).then_some(stop - 3.0),
                };
                if let Some(at) = hook {
                    rect_quad(d, area(at, across, 1.0, 4.0), line, clip);
                }
            });
        }
        for &(button, b) in &self.buttons {
            match button {
                Button::Group { axis, group } => {
                    let folded = self.book.sheet(self.sheet);
                    let folded = folded.is_some_and(|s| s.is_folded(axis, group));
                    box_quad(d, b, all);
                    let mut stroke = |w: f32, h: f32| {
                        let at = b.center() - point(px(w / 2.0), px(h / 2.0));
                        let r = Bounds::new(at, size(px(w), px(h)));
                        rect_quad(d, r, color(theme::TEXT), all);
                    };
                    stroke(5.0, 1.0);
                    if folded {
                        stroke(1.0, 5.0);
                    }
                }
                Button::Level { level, .. } => {
                    box_quad(d, b, all);
                    let text = plain_line(window, &level.to_string(), 9.0, color(theme::TEXT));
                    let x = b.center().x - text.width / 2.0;
                    d.push(Draw::Line(Box::new(text), point(x, b.top()), all, BOX));
                }
                _ => {}
            }
        }
    }

    pub(crate) fn press_group(&mut self, button: Button, cx: &mut Context<Self>) {
        let (axis, change) = match button {
            Button::Group { axis, group } => {
                let sheet = self.book.sheet(self.sheet);
                let folded = sheet.is_some_and(|s| s.is_folded(axis, group));
                (axis, OutlineChange::Fold(group, !folded))
            }
            Button::Level { axis, level } => (axis, OutlineChange::Level(level)),
            _ => return,
        };
        self.change_groups(axis, change, cx);
    }

    fn change_groups(&mut self, axis: Axis, change: OutlineChange, cx: &mut Context<Self>) {
        let done = self.book.change_outline(self.sheet, axis, change);
        self.message = done.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    /// Puts the selected rows or columns into a group, or takes them out of
    /// one. Asks which when single cells are selected.
    pub fn group_lines(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.active_pivot().is_some() {
            return match on {
                true => self.open_pivot_group(cx),
                false => self.ungroup_pivot(cx),
            };
        }
        if !self.finish_edit(cx) {
            return;
        }
        let r = self.rect();
        match (r.full_rows(), r.full_cols()) {
            (true, false) => self.group_axis(Axis::Rows, on, cx),
            (false, true) => self.group_axis(Axis::Cols, on, cx),
            _ => {
                let across = r.rows() == 1 && r.cols() > 1;
                let names = ["Rows", "Columns"];
                let controls = vec![choice(&names, usize::from(across))];
                self.open_form(Which { on }, controls, cx);
            }
        }
    }

    fn group_axis(&mut self, axis: Axis, on: bool, cx: &mut Context<Self>) {
        let r = self.rect();
        let (first, last) = match axis {
            Axis::Rows => (r.top, r.bottom),
            Axis::Cols => (r.left, r.right),
        };
        let change = match on {
            true => OutlineChange::Group { first, last },
            false => OutlineChange::Ungroup { first, last },
        };
        self.change_groups(axis, change, cx);
    }

    /// Takes away all groups of the sheet; what was folded shows again.
    pub fn clear_outline(&mut self, cx: &mut Context<Self>) {
        let sheet = self.sheet;
        let done = self.book.clear_outline(sheet);
        self.message = done.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    /// Folds or opens the groups around the active cell.
    pub fn fold_here(&mut self, folded: bool, cx: &mut Context<Self>) {
        let at = self.sel.active;
        let found = [(Axis::Rows, at.row), (Axis::Cols, at.col)]
            .into_iter()
            .find_map(|(axis, line)| {
                let o = self.axis_of(axis)?;
                let sheet = self.book.sheet(self.sheet)?;
                let beside = match o.after {
                    true => line.checked_sub(1)?,
                    false => line + 1,
                };
                // On the line with a box it is that group.
                let own = o.group_at(beside, o.level(line) + 1);
                let own = own.filter(|g| sheet.is_folded(axis, *g) != folded);
                let around = || o.group_at(line, o.level(line)).filter(|_| folded);
                Some((axis, own.or_else(around)?))
            });
        match found {
            Some((axis, g)) => self.change_groups(axis, OutlineChange::Fold(g, folded), cx),
            None => {
                self.message = Some("There is no group at this cell".into());
                self.done(cx);
            }
        }
    }
}

fn box_quad(d: &mut Vec<Draw>, b: Bounds<Pixels>, clip: Bounds<Pixels>) {
    let frame = quad(
        b,
        px(1.),
        color(theme::SURFACE),
        px(1.),
        color(theme::HEADER_TEXT),
        BorderStyle::Solid,
    );
    d.push(Draw::Quad(frame, clip));
}

/// Asks whether rows or columns are meant.
struct Which {
    on: bool,
}

impl Dialog for Which {
    fn title(&self) -> SharedString {
        if self.on { "Group" } else { "Ungroup" }.into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("What", [0])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let axis = [Axis::Rows, Axis::Cols][chosen(controls, 0).min(1)];
        view.group_axis(axis, self.on, cx);
        view.message.take().map_or(Ok(()), Err)
    }
}
