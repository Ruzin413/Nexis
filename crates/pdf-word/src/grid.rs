//! Tables from the lines that are drawn around their cells.

use std::ops::Range;

use crate::page::{Area, Rule, Sheet};

/// How far lines that belong together may be apart.
const NEAR: f32 = 2.5;
/// Pages with more lines than this are drawings.
const MAX_RULES: usize = 3000;
const MAX_SLOTS: usize = 40_000;
const MAX_COLUMNS: usize = 63;

/// A table as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The edges of the columns and rows.
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    pub cells: Vec<GridCell>,
    /// The width and colour of its lines; `None` without lines.
    pub line: Option<(f32, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridCell {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
    pub fill: Option<u32>,
    /// Lines at the top, left, bottom and right.
    pub lines: [bool; 4],
}

impl Grid {
    pub fn area(&self) -> Area {
        Area {
            x0: self.xs[0],
            y0: self.ys[0],
            x1: self.xs[self.xs.len() - 1],
            y1: self.ys[self.ys.len() - 1],
        }
    }

    /// Adds an edge between columns, and says which one it is.
    pub fn split(&mut self, x: f32) -> usize {
        let at = self.xs.partition_point(|edge| *edge < x);
        self.xs.insert(at, x);
        for cell in &mut self.cells {
            cell.columns.start += usize::from(cell.columns.start >= at);
            cell.columns.end += usize::from(cell.columns.end >= at);
        }
        at
    }

    pub fn cell_area(&self, cell: &GridCell) -> Area {
        Area {
            x0: self.xs[cell.columns.start],
            y0: self.ys[cell.rows.start],
            x1: self.xs[cell.columns.end],
            y1: self.ys[cell.rows.end],
        }
    }
}

/// Joins rules that lie on one line and meet.
pub fn joined(rules: &[Rule]) -> Vec<Rule> {
    let mut rules = rules.to_vec();
    rules.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out: Vec<Rule> = Vec::new();
    for group in rules.chunk_by_mut(|a, b| b.at - a.at < 0.8) {
        group.sort_by(|a, b| a.from.total_cmp(&b.from));
        let mut last: Option<Rule> = None;
        for rule in group.iter() {
            match &mut last {
                Some(last) if rule.from <= last.to + 3.0 => last.to = last.to.max(rule.to),
                _ => out.extend(last.replace(*rule)),
            }
        }
        out.extend(last);
    }
    out
}

/// The places of lines, those next to one another as one.
fn places(at: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut all: Vec<f32> = at.collect();
    all.sort_by(f32::total_cmp);
    all.dedup_by(|b, a| *b - *a < NEAR);
    all
}

fn nearest(places: &[f32], at: f32) -> Option<usize> {
    let next = places.partition_point(|place| *place < at);
    let around = [next.checked_sub(1), Some(next)];
    around.into_iter().flatten().find(|&index| {
        let place = places.get(index);
        place.is_some_and(|place| (place - at).abs() < NEAR + 0.5)
    })
}

/// The tables on a page, from top to bottom.
pub fn find(sheet: &Sheet) -> Vec<Grid> {
    let across = joined(&sheet.across);
    let down = joined(&sheet.down);
    if across.len() < 2 || down.is_empty() || across.len() + down.len() > MAX_RULES {
        return Vec::new();
    }
    // Which lines touch one another, directly or through others.
    let mut group: Vec<usize> = (0..across.len() + down.len()).collect();
    fn root(group: &mut [usize], mut index: usize) -> usize {
        while group[index] != index {
            group[index] = group[group[index]];
            index = group[index];
        }
        index
    }
    for (a, h) in across.iter().enumerate() {
        for (d, v) in down.iter().enumerate() {
            let meet = (h.from - NEAR..=h.to + NEAR).contains(&v.at)
                && (v.from - NEAR..=v.to + NEAR).contains(&h.at);
            if meet {
                let a = root(&mut group, a);
                let b = root(&mut group, across.len() + d);
                group[a] = b;
            }
        }
    }
    let mut roots: Vec<usize> = (0..group.len()).map(|i| root(&mut group, i)).collect();
    let of = |roots: &[usize], root: usize| -> (Vec<Rule>, Vec<Rule>) {
        let is_in = |index: usize| roots[index] == root;
        let own_across = (0..across.len()).filter(|i| is_in(*i));
        let own_down = (0..down.len()).filter(|i| is_in(across.len() + i));
        (
            own_across.map(|i| across[i]).collect(),
            own_down.map(|i| down[i]).collect(),
        )
    };
    let all = roots.clone();
    roots.sort_unstable();
    roots.dedup();
    let mut grids: Vec<Grid> = roots
        .into_iter()
        .filter_map(|root| {
            let (across, down) = of(&all, root);
            grid(&across, &down, &sheet.fills)
        })
        .collect();
    // A table inside a cell of another stays text there.
    let areas: Vec<Area> = grids.iter().map(Grid::area).collect();
    grids.retain(|grid| {
        let own = grid.area();
        let (x, y) = ((own.x0 + own.x1) / 2.0, (own.y0 + own.y1) / 2.0);
        let around = |area: &&Area| {
            area.contains(x, y) && area.width() * area.height() > own.width() * own.height() * 1.01
        };
        areas.iter().find(around).is_none()
    });
    grids.sort_by(|a, b| a.ys[0].total_cmp(&b.ys[0]));
    grids
}

/// Rectangles with nothing but text in them, which are no tables: the sides,
/// the line and the colour behind.
pub fn frames(sheet: &Sheet, grids: &[Grid]) -> Vec<(Area, (f32, u32), Option<u32>)> {
    let across = joined(&sheet.across);
    let down = joined(&sheet.down);
    if across.len() + down.len() > 400 {
        return Vec::new();
    }
    let near = |a: f32, b: f32| (a - b).abs() < NEAR;
    let mut out: Vec<(Area, (f32, u32), Option<u32>)> = Vec::new();
    for (index, top) in across.iter().enumerate() {
        let below = across[index + 1..].iter();
        let bottom = below
            .filter(|rule| near(rule.from, top.from) && near(rule.to, top.to))
            .find(|rule| rule.at - top.at > 10.0);
        let Some(bottom) = bottom else { continue };
        let has_side = |x: f32| {
            let mut sides = down.iter();
            sides.any(|side| {
                near(side.at, x) && side.from < top.at + NEAR && side.to > bottom.at - NEAR
            })
        };
        let area = Area {
            x0: top.from,
            y0: top.at,
            x1: top.to,
            y1: bottom.at,
        };
        let is_known = grids.iter().any(|grid| grid.area().touches(&area, 0.0))
            || out.iter().any(|known| known.0.touches(&area, -1.0));
        if area.width() < 24.0 || is_known || !has_side(top.from) || !has_side(top.to) {
            continue;
        }
        let (x, y) = ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
        let fills = sheet.fills.iter().rev();
        let mut fills = fills.filter(|fill| {
            fill.0.contains(x, y) && (fill.0.width() - area.width()).abs() < NEAR * 2.0
        });
        let fill = fills.next().map(|fill| fill.1);
        out.push((area, (top.width, top.color), fill));
    }
    out
}

fn grid(across: &[Rule], down: &[Rule], fills: &[(Area, u32)]) -> Option<Grid> {
    let mut xs = places(down.iter().map(|rule| rule.at));
    let mut ys = places(across.iter().map(|rule| rule.at));
    // Tables are often open at the sides.
    let from = across.iter().map(|rule| rule.from).fold(f32::MAX, f32::min);
    let to = across.iter().map(|rule| rule.to).fold(f32::MIN, f32::max);
    if from < *xs.first()? - 8.0 {
        xs.insert(0, from);
    }
    if to > *xs.last()? + 8.0 {
        xs.push(to);
    }
    let from = down.iter().map(|rule| rule.from).fold(f32::MAX, f32::min);
    let to = down.iter().map(|rule| rule.to).fold(f32::MIN, f32::max);
    if from < *ys.first()? - 8.0 {
        ys.insert(0, from);
    }
    if to > *ys.last()? + 8.0 {
        ys.push(to);
    }
    let (columns, rows) = (xs.len() - 1, ys.len() - 1);
    if columns * rows < 2 || columns * rows > MAX_SLOTS || columns > MAX_COLUMNS {
        return None;
    }

    // Lines at the left of each column and at the top of each row.
    let mut left = vec![false; (columns + 1) * rows];
    for rule in down {
        let Some(column) = nearest(&xs, rule.at) else {
            continue;
        };
        for row in 0..rows {
            let near = (ys[row + 1] - ys[row]) * 0.2;
            if rule.from <= ys[row] + near && rule.to >= ys[row + 1] - near {
                left[row * (columns + 1) + column] = true;
            }
        }
    }
    let mut top = vec![false; columns * (rows + 1)];
    for rule in across {
        let Some(row) = nearest(&ys, rule.at) else {
            continue;
        };
        for column in 0..columns {
            let near = (xs[column + 1] - xs[column]) * 0.2;
            if rule.from <= xs[column] + near && rule.to >= xs[column + 1] - near {
                top[row * columns + column] = true;
            }
        }
    }
    let left = |row: usize, column: usize| left[row * (columns + 1) + column];
    let top = |row: usize, column: usize| top[row * columns + column];

    let mut taken = vec![false; columns * rows];
    let mut cells = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            if taken[row * columns + column] {
                continue;
            }
            let mut to = column + 1;
            while to < columns && !left(row, to) && !taken[row * columns + to] {
                to += 1;
            }
            let mut below = row + 1;
            while below < rows
                && (column..to).all(|c| !top(below, c) && !taken[below * columns + c])
                && (column + 1..to).all(|c| !left(below, c))
            {
                below += 1;
            }
            for row in row..below {
                taken[row * columns + column..row * columns + to].fill(true);
            }
            cells.push(GridCell {
                rows: row..below,
                columns: column..to,
                fill: None,
                lines: [
                    (column..to).all(|c| top(row, c)),
                    (row..below).all(|r| left(r, column)),
                    (column..to).all(|c| top(below, c)),
                    (row..below).all(|r| left(r, to)),
                ],
            });
        }
    }
    let line = across.iter().chain(down).max_by(|a, b| {
        let length = |rule: &Rule| rule.to - rule.from;
        length(a).total_cmp(&length(b))
    });
    let mut grid = Grid {
        xs,
        ys,
        cells,
        line: line.map(|line| (line.width, line.color)),
    };
    add_fills(&mut grid, fills);
    Some(grid)
}

/// Gives cells the colour of the areas behind them.
pub fn add_fills(grid: &mut Grid, fills: &[(Area, u32)]) {
    let around = grid.area();
    let near: Vec<&(Area, u32)> = fills.iter().filter(|f| f.0.touches(&around, 0.0)).collect();
    if near.len() > 5000 {
        return;
    }
    for index in 0..grid.cells.len() {
        let area = grid.cell_area(&grid.cells[index]);
        let middle = (area.y0 + area.y1) / 2.0;
        let is_behind = |fill: &&&(Area, u32)| {
            fill.0.contains((area.x0 + area.x1) / 2.0, middle)
                && fill.0.width() > area.width() * 0.7
                && fill.0.height() > area.height() * 0.4
        };
        let color = near.iter().rev().find(is_behind).map(|fill| fill.1);
        grid.cells[index].fill = color.filter(|color| *color != 0xFF_FFFF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(at: f32, from: f32, to: f32) -> Rule {
        Rule {
            at,
            from,
            to,
            width: 0.5,
            color: 0,
        }
    }

    #[test]
    fn missing_lines_join_cells() {
        // Two columns and three rows; the first row is one cell, and the
        // second column has one cell in the rows below.
        let sheet = Sheet {
            across: vec![
                rule(10.0, 0.0, 100.0),
                rule(30.0, 0.0, 49.8),
                rule(30.2, 50.2, 100.0),
                rule(50.0, 0.0, 50.0),
                rule(70.0, 0.0, 100.0),
            ],
            down: vec![
                rule(0.0, 10.0, 70.0),
                rule(50.0, 30.0, 70.0),
                rule(100.0, 10.0, 70.0),
            ],
            fills: vec![(
                Area {
                    x0: 0.0,
                    y0: 10.0,
                    x1: 100.0,
                    y1: 30.0,
                },
                0xD9D9D9,
            )],
            ..Sheet::default()
        };
        let grids = find(&sheet);
        assert_eq!(grids.len(), 1);
        let cells: Vec<_> = grids[0]
            .cells
            .iter()
            .map(|c| (c.rows.clone(), c.columns.clone(), c.fill))
            .collect();
        assert_eq!(
            cells,
            [
                (0..1, 0..2, Some(0xD9D9D9)),
                (1..2, 0..1, None),
                (1..3, 1..2, None),
                (2..3, 0..1, None)
            ]
        );
    }

    #[test]
    fn a_frame_is_no_table() {
        let sheet = Sheet {
            across: vec![rule(10.0, 0.0, 100.0), rule(70.0, 0.0, 100.0)],
            down: vec![rule(0.0, 10.0, 70.0), rule(100.0, 10.0, 70.0)],
            ..Sheet::default()
        };
        assert!(find(&sheet).is_empty());
    }
}
