//! The order to calculate cells in: each after the cells it reads.

use std::collections::HashMap;

use crate::value::{Area, CellAddr};

/// Arrays wider than this are kept in a list instead of column by column.
const WIDE: u32 = 64;

/// One step of a calculation; cells are given by number.
pub(crate) enum Step {
    Cell(usize),
    /// Cells that read each other in a circle.
    Circle(Vec<usize>),
}

/// Spans of rows in the columns they lie in, sorted. In one column the spans
/// do not overlap.
#[derive(Default)]
struct Columns(Vec<((u32, u32), Vec<Span>)>);

struct Span {
    first: u32,
    last: u32,
    cell: usize,
}

impl Columns {
    fn new(mut spans: Vec<(u32, u32, Span)>) -> Self {
        spans.sort_unstable_by_key(|(sheet, col, s)| (*sheet, *col, s.first));
        let mut out: Vec<((u32, u32), Vec<Span>)> = Vec::new();
        for (sheet, col, span) in spans {
            match out.last_mut() {
                Some((key, list)) if *key == (sheet, col) => list.push(span),
                _ => out.push(((sheet, col), vec![span])),
            }
        }
        Columns(out)
    }

    fn next(&self, area: &Area, at: &mut Position) -> Option<usize> {
        if self.0.is_empty() {
            return None;
        }
        let first = (area.sheet, area.first_col);
        let col = at
            .col
            .get_or_insert_with(|| self.0.partition_point(|(key, _)| *key < first));
        loop {
            let (key, spans) = self.0.get(*col)?;
            if *key > (area.sheet, area.last_col) {
                return None;
            }
            let row = at
                .row
                .get_or_insert_with(|| spans.partition_point(|s| s.last < area.first_row));
            if let Some(s) = spans.get(*row).filter(|s| s.first <= area.last_row) {
                *row += 1;
                return Some(s.cell);
            }
            *col += 1;
            at.row = None;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Position {
    col: Option<usize>,
    row: Option<usize>,
}

/// How far a search for the cells of an area has come.
#[derive(Clone, Copy, Default)]
struct Cursor {
    stage: u8,
    position: Position,
    wide: usize,
}

/// Where the values of the cells to calculate appear.
pub(crate) struct Places {
    cells: Columns,
    filled: Columns,
    wide: Vec<(Area, usize)>,
}

impl Places {
    fn new(cells: &[CellAddr], filled: &dyn Fn(CellAddr) -> Option<Area>) -> Self {
        let mut single = Vec::with_capacity(cells.len());
        let mut arrays = Vec::new();
        let mut wide = Vec::new();
        for (cell, c) in cells.iter().enumerate() {
            let span = |first, last| Span { first, last, cell };
            single.push((c.sheet, c.col, span(c.row, c.row)));
            match filled(*c) {
                Some(a) if a.cols() > WIDE => wide.push((a, cell)),
                Some(a) => arrays.extend(
                    (a.first_col..=a.last_col)
                        .map(|col| (a.sheet, col, span(a.first_row, a.last_row))),
                ),
                None => {}
            }
        }
        Places {
            cells: Columns::new(single),
            filled: Columns::new(arrays),
            wide,
        }
    }

    /// The next cell with a value in the area; a cell can come repeatedly.
    fn next(&self, area: &Area, at: &mut Cursor) -> Option<usize> {
        if at.stage == 0 {
            if let Some(c) = self.cells.next(area, &mut at.position) {
                return Some(c);
            }
            at.stage = 1;
            at.position = Position::default();
        }
        if at.stage == 1 {
            if let Some(c) = self.filled.next(area, &mut at.position) {
                return Some(c);
            }
            at.stage = 2;
        }
        while let Some((a, c)) = self.wide.get(at.wide) {
            at.wide += 1;
            if a.intersects(area) {
                return Some(*c);
            }
        }
        None
    }

    /// Whether `wanted` holds for any cell with a value in the area.
    pub fn any(&self, area: &Area, wanted: &mut dyn FnMut(usize) -> bool) -> bool {
        let mut at = Cursor::default();
        while let Some(c) = self.next(area, &mut at) {
            if wanted(c) {
                return true;
            }
        }
        false
    }
}

struct Frame<'a> {
    node: usize,
    /// The areas a cell reads; empty for the node of an area.
    reads: &'a [Area],
    next: usize,
    cursor: Cursor,
}

/// Orders `cells`, starting from `roots`; `reads` gives the areas a cell
/// reads and `filled` those its array fills. Tarjan's algorithm without
/// recursion. Areas are nodes of their own, so a range that a thousand
/// formulas read is gone through once.
pub(crate) fn calculation_order<'a>(
    cells: &[CellAddr],
    roots: &[usize],
    reads: &dyn Fn(CellAddr) -> &'a [Area],
    filled: &dyn Fn(CellAddr) -> Option<Area>,
) -> (Vec<Step>, Places) {
    const UNSEEN: usize = usize::MAX;
    const DONE: usize = usize::MAX - 1;
    let places = Places::new(cells, filled);
    let n = cells.len();
    let mut areas: Vec<Area> = Vec::new();
    let mut area_nodes: HashMap<Area, usize> = HashMap::new();
    // When a node was first seen; `DONE` once its circle is complete.
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0; n];
    let mut reads_itself = vec![false; n];
    let mut stack = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    let mut counter = 0;
    let mut out = Vec::with_capacity(roots.len());
    for &root in roots {
        if index[root] != UNSEEN {
            continue;
        }
        let mut enter = Some(root);
        loop {
            if let Some(node) = enter.take() {
                index[node] = counter;
                low[node] = counter;
                counter += 1;
                stack.push(node);
                frames.push(Frame {
                    node,
                    reads: if node < n { reads(cells[node]) } else { &[] },
                    next: 0,
                    cursor: Cursor::default(),
                });
            }
            let Some(top) = frames.last_mut() else { break };
            let v = top.node;
            let successor = if v >= n {
                places.next(&areas[v - n], &mut top.cursor)
            } else {
                loop {
                    let Some(area) = top.reads.get(top.next) else {
                        break None;
                    };
                    if area.count() == 1 {
                        if let Some(c) = places.next(area, &mut top.cursor) {
                            break Some(c);
                        }
                        top.next += 1;
                        top.cursor = Cursor::default();
                        continue;
                    }
                    top.next += 1;
                    if let Some(&node) = area_nodes.get(area) {
                        break Some(node);
                    }
                    if places.next(area, &mut Cursor::default()).is_some() {
                        let node = index.len();
                        area_nodes.insert(*area, node);
                        areas.push(*area);
                        index.push(UNSEEN);
                        low.push(0);
                        break Some(node);
                    }
                }
            };
            if let Some(w) = successor {
                if index[w] == UNSEEN {
                    enter = Some(w);
                } else if index[w] != DONE {
                    low[v] = low[v].min(index[w]);
                    if v == w {
                        reads_itself[v] = true;
                    }
                }
                continue;
            }
            frames.pop();
            if let Some(f) = frames.last() {
                low[f.node] = low[f.node].min(low[v]);
            }
            if low[v] != index[v] {
                continue;
            }
            let start = stack.iter().rposition(|w| *w == v).unwrap_or(0);
            let circle = stack.len() - start > 1 || v < n && reads_itself[v];
            let members = stack.drain(start..);
            let mut found = Vec::new();
            for w in members {
                index[w] = DONE;
                if w < n {
                    found.push(w);
                }
            }
            if circle {
                found.sort_unstable();
                out.push(Step::Circle(found));
            } else if v < n {
                out.push(Step::Cell(v));
            }
        }
    }
    (out, places)
}
