//! The pages of a document as one text with sections.

use std::collections::HashMap;

use crate::fonts::measures;
use crate::grid::{Grid, GridCell};
use crate::layout::{Band, Block, Boxed, Float, Line, MARGIN, Table, Thing};
use crate::page::{Area, Shown};
pub use crate::para::Pitches;
use crate::para::{Para, paragraphs};

/// The area of the text on pages of one size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Text with the same page and columns.
#[derive(Clone, Debug)]
pub struct Section {
    pub frame: Frame,
    /// The sides of the columns.
    pub columns: Vec<(f32, f32)>,
    /// Starts on the page where the one before it ends.
    pub is_continuous: bool,
    /// The page numbers start here with 1.
    pub restarts: bool,
}

#[derive(Clone, Debug)]
pub enum Item {
    Para(Para),
    Table(Box<Table>),
    Shown(Shown),
    /// Nothing but what has its own place on the page.
    Anchor(Vec<Float>),
}

/// Something in the text and where it was.
#[derive(Clone, Debug)]
pub struct Placed {
    pub item: Item,
    pub page: usize,
    pub section: usize,
    /// The sides of its column.
    pub sides: (f32, f32),
    /// The room to what is above in the column; the lines there count with
    /// single spacing. `None` at the top.
    pub gap: Option<f32>,
    /// How far below the top of its column it starts if it is the first there.
    pub from_top: Option<f32>,
    /// The room left below it in its column if it is the last there.
    pub rest: Option<f32>,
}

pub struct Page {
    pub width: f32,
    pub height: f32,
    /// Where its footnotes start and end.
    pub notes: Option<(f32, f32)>,
    /// What has a place on the page only.
    pub fixed: Vec<Float>,
    pub bands: Vec<Band>,
}

/// The first edge with the measures of the font, and the last.
fn edges(line: &Line) -> (f32, f32) {
    let mut above: f32 = 0.0;
    let mut below: f32 = 0.0;
    for run in line.chunks.iter().flat_map(|chunk| &chunk.runs) {
        let (height, ascent) = measures(&run.look.family);
        let size = if run.extras.rise == 0 {
            run.look.size
        } else {
            0.0
        };
        above = above.max(ascent * size);
        below = below.max((height - ascent) * size);
    }
    (line.y - above, line.y + below)
}

impl Item {
    pub fn top(&self) -> f32 {
        match self {
            Self::Para(para) => edges(&para.lines[0]).0,
            Self::Table(table) => table.grid.ys[0],
            Self::Shown(shown) => shown.area.y0,
            Self::Anchor(_) => 0.0,
        }
    }

    fn bottom(&self) -> f32 {
        match self {
            Self::Para(para) => edges(&para.lines[para.lines.len() - 1]).1,
            Self::Table(table) => table.grid.area().y1,
            Self::Shown(shown) => shown.area.y1,
            Self::Anchor(_) => 0.0,
        }
    }
}

/// A usual margin near `value`, in points.
fn nice(value: f32, room: f32) -> f32 {
    // Inches and centimetres.
    let near = |step: f32| (value / step).round() * step;
    [
        near(36.0),
        near(28.346),
        near(18.0),
        near(14.173),
        near(7.2),
    ]
    .into_iter()
    .find(|nice| (nice - value).abs() <= room && *nice > 0.0)
    .unwrap_or(value)
}

fn body_lines(band: &Band) -> impl Iterator<Item = &Line> {
    band.blocks
        .iter()
        .flatten()
        .filter_map(|block| match block {
            Block::Line(line) => Some(line),
            _ => None,
        })
}

/// The frame of pages that have one size.
fn frame(pages: &[&Page]) -> Frame {
    let (width, height) = (pages[0].width, pages[0].height);
    let mut starts: HashMap<i32, usize> = HashMap::new();
    let mut count = 0;
    let mut most: f32 = 0.0;
    let mut least = f32::MAX;
    let (mut first, mut last) = (f32::MAX, 0.0f32);
    let mut pitch: f32 = 14.0;
    for page in pages {
        last = last.max(page.notes.map_or(0.0, |notes| notes.1));
        for band in &page.bands {
            for line in band.blocks[0].iter().filter_map(line_of) {
                *starts.entry((line.x0 * 2.0).round() as i32).or_default() += 1;
                count += 1;
                least = least.min(line.x0);
            }
            for line in band.blocks[band.blocks.len() - 1]
                .iter()
                .filter_map(line_of)
            {
                most = most.max(line.x1);
            }
            for block in band.blocks.iter().flatten() {
                let area = block.area();
                // The picture of a page has no margins.
                if area.width() * area.height() > width * height * 0.5 && line_of(block).is_none() {
                    continue;
                }
                let (top, bottom) = match block {
                    Block::Line(line) => {
                        pitch = pitch.max(line.size * 1.4);
                        edges(line)
                    }
                    other => (other.area().y0, other.area().y1),
                };
                first = first.min(top);
                last = last.max(bottom);
            }
        }
    }
    let usual = |at: &i32| -> usize {
        let near = (at - 2..=at + 2).filter_map(|at| starts.get(&at));
        near.sum()
    };
    let often = starts.keys().filter(|at| usual(at) * 20 >= count.max(1));
    let left = often.min().map_or(72.0, |at| *at as f32 / 2.0);
    // Few lines in the middle say nothing about the margin.
    let left = if left > width * 0.3 {
        72.0f32.min(width * 0.15)
    } else {
        left
    };
    let left = nice(left, 0.7);

    // Text that is not justified ends anywhere before the margin. Whether
    // the margins are equal shows in the words that did not fit.
    let even = width - left;
    let (mut fits, mut fails) = (0, 0);
    for page in pages {
        for band in page.bands.iter().filter(|band| band.columns.len() == 1) {
            let lines: Vec<&Line> = body_lines(band).collect();
            for pair in lines.windows(2) {
                let is_next = (pair[0].x0 - left).abs() < 1.0
                    && (pair[1].x0 - left).abs() < 1.0
                    && (pair[0].size - pair[1].size).abs() < 0.3
                    && pair[1].y - pair[0].y < pair[1].size * 1.6
                    && pair[0].x1 > most - 60.0;
                if is_next {
                    let word = pair[1].chunks[0].first_word + pair[1].size * 0.2;
                    if pair[0].x1 + word < even - 2.0 {
                        fails += 1;
                    } else {
                        fits += 1;
                    }
                }
            }
        }
    }
    let right = if most <= even + 1.0 && fails <= fits {
        even
    } else if most > 0.0 {
        width - nice(width - most, 0.7)
    } else {
        even
    };
    if first > last {
        (first, last) = (height * 0.1, height * 0.9);
    }
    let mut top = nice(first.max(0.0), 1.6);
    // The room above a heading at the start is no part of the margin.
    if pages.len() < 4 && top > left + 2.0 && top - left <= 40.0 {
        top = left;
    }
    // The bottom margin is like the top one if it can be.
    let below = height - last;
    let is_full = pages.len() > 3;
    let bottom = if top <= below + 2.0 && (!is_full || below - top < pitch * 2.0) {
        height - top
    } else {
        let step = [72.0, 70.87, 56.69, 54.0, 36.0, 28.35];
        let fitting = step
            .into_iter()
            .find(|m| *m <= below + 2.0 && below - m < pitch);
        height - fitting.unwrap_or(below)
    };
    Frame {
        width,
        height,
        left,
        right: right.clamp(left + 36.0, width.max(left + 36.0)),
        top,
        bottom,
    }
}

fn line_of(block: &Block) -> Option<&Line> {
    match block {
        Block::Line(line) => Some(line),
        _ => None,
    }
}

/// The sides of the columns of a section, from the text in them.
fn columns(band: &Band, frame: &Frame) -> Vec<(f32, f32)> {
    let count = band.columns.len();
    if count == 1 {
        return vec![(frame.left, frame.right)];
    }
    let mut starts: Vec<f32> = band.columns.iter().map(|column| column.0).collect();
    if (starts[0] - frame.left).abs() < 4.0 {
        starts[0] = frame.left;
    }
    let step = (starts[count - 1] - starts[0]) / (count - 1) as f32;
    let mut is_even = starts
        .windows(2)
        .all(|pair| (pair[1] - pair[0] - step).abs() < 3.0);
    // The last ones may be empty: as many as have room.
    let widest = band.columns.iter().map(|column| column.1 - column.0);
    let widest = widest.fold(0.0, f32::max);
    let all = ((frame.right - starts[0] + step - widest) / step).round() as usize;
    let width = frame.right - starts[0] - step * (all.max(1) - 1) as f32;
    is_even &= all >= count && all <= 12 && width >= widest - 1.0 && width < step;
    if is_even {
        let first = starts[0];
        starts.extend((count..all).map(|index| first + step * index as f32));
        return starts.iter().map(|start| (*start, start + width)).collect();
    }
    let last = frame.right.max(band.columns[count - 1].1);
    let end = |index: usize| {
        if index == count - 1 {
            last
        } else {
            band.columns[index].1
        }
    };
    (0..count)
        .map(|index| (starts[index], end(index)))
        .collect()
}

fn is_same_place(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.0 - b.0).abs() < 8.0)
}

/// Puts the pages together. The page numbers start again on page `restart`.
pub fn flow(pages: Vec<Page>, restart: Option<usize>) -> (Vec<Section>, Vec<Placed>) {
    // Pages of one size have one frame, turned ones have their own.
    let size = |page: &Page| (page.width.round() as i32, page.height.round() as i32);
    let mut sizes: HashMap<(i32, i32), Vec<&Page>> = HashMap::new();
    for page in &pages {
        sizes.entry(size(page)).or_default().push(page);
    }
    let frames: HashMap<(i32, i32), Frame> = sizes
        .into_iter()
        .map(|(size, pages)| (size, frame(&pages)))
        .collect();
    let mut groups: Vec<Vec<Line>> = Vec::new();
    for column in pages
        .iter()
        .flat_map(|page| &page.bands)
        .flat_map(|band| &band.blocks)
    {
        for blocks in column.chunk_by(|a, b| line_of(a).is_some() == line_of(b).is_some()) {
            groups.push(blocks.iter().filter_map(line_of).cloned().collect());
        }
    }
    let pitches = Pitches::of(groups.iter().map(Vec::as_slice));
    drop(groups);

    let mut sections: Vec<Section> = Vec::new();
    let mut out: Vec<Placed> = Vec::new();
    for (number, page) in pages.into_iter().enumerate() {
        let frame = frames[&size(&page)];
        let end = page.notes.map_or(frame.bottom, |notes| notes.0);
        let mut bottom: Option<f32> = None;
        let first = out.len();
        let fixed = page.fixed;
        for (at, band) in page.bands.into_iter().enumerate() {
            let mut band = band;
            let mut columns = columns(&band, &frame);
            // The last page of a text in columns may only have the first one.
            if let Some(section) = sections.last().filter(|section| {
                let sides = band.columns[0];
                let first = section.columns[0];
                at == 0
                    && band.columns.len() == 1
                    && section.columns.len() > 1
                    && section.frame == frame
                    && (sides.0 - first.0).abs() < 8.0
                    && sides.1 < first.1 + 4.0
            }) {
                columns.clone_from(&section.columns);
                band.blocks.resize_with(columns.len(), Vec::new);
            }
            let is_same = sections.last().is_some_and(|section| {
                section.frame == frame && is_same_place(&section.columns, &columns)
            });
            let restarts = at == 0 && restart == Some(number) && number > 0;
            if !is_same || restarts {
                sections.push(Section {
                    frame,
                    columns: columns.clone(),
                    is_continuous: at > 0,
                    restarts,
                });
            }
            let section = sections.len() - 1;
            let mut lowest: Option<f32> = None;
            for (blocks, sides) in band.blocks.into_iter().zip(columns) {
                let items = column_items(blocks, sides, &pitches);
                // Text below another part of the page keeps its room.
                let above = bottom.filter(|_| lowest.is_none() && at > 0);
                let own = add_column(
                    &mut out,
                    items,
                    (number, section, sides),
                    (frame.top, end),
                    above,
                );
                lowest = Some(lowest.unwrap_or(0.0).max(own));
            }
            bottom = lowest.or(bottom);
        }
        if fixed.is_empty() {
            continue;
        }
        // A paragraph that starts on this page holds them.
        let holder = out[first..].iter_mut().find_map(|own| match &mut own.item {
            Item::Para(para) => Some(&mut para.lines[0]),
            _ => None,
        });
        match holder {
            Some(line) => line.floats.extend(fixed),
            None => {
                let columns = vec![(frame.left, frame.right)];
                if sections.is_empty() {
                    sections.push(Section {
                        frame,
                        columns: columns.clone(),
                        is_continuous: false,
                        restarts: false,
                    });
                }
                out.push(Placed {
                    item: Item::Anchor(fixed),
                    page: number,
                    section: sections.len() - 1,
                    sides: columns[0],
                    gap: None,
                    from_top: None,
                    rest: None,
                });
            }
        }
    }
    (sections, out)
}

/// Takes out what stands beside text or behind it, and gives it to the line
/// next to its top. The lines beside it get the room that it takes back, so
/// that they look like all others.
fn take_floats(blocks: Vec<Block>, sides: (f32, f32)) -> Vec<Block> {
    // A table as wide as the column has nothing beside it.
    let is_side = |table: &Table| table.grid.area().width() < (sides.1 - sides.0) * 0.7;
    let is_thing = |block: &Block| match block {
        Block::Shown(_) | Block::Boxed(_) => true,
        Block::Table(table) => is_side(table),
        Block::Line(_) => false,
    };
    if !blocks.iter().any(is_thing) {
        return blocks;
    }
    let mut blocks: Vec<Option<Block>> = blocks.into_iter().map(Some).collect();
    for index in 0..blocks.len() {
        let Some(area) = blocks[index]
            .as_ref()
            .filter(|b| is_thing(b))
            .map(Block::area)
        else {
            continue;
        };
        let (mut beside, mut on) = (Vec::new(), Vec::new());
        for (at, block) in blocks.iter().enumerate() {
            let Some(line) = block.as_ref().and_then(line_of) else {
                continue;
            };
            if line.y < area.y0 + 2.0 || line.y - line.size * 0.7 > area.y1 - 1.0 {
                continue;
            }
            if line.x1 <= area.x0 + 2.0 || line.x0 >= area.x1 - 2.0 {
                beside.push(at);
            } else {
                on.push(at);
            }
        }
        let is_shown = matches!(blocks[index], Some(Block::Shown(_)));
        let is_behind = !on.is_empty() && is_shown;
        // One line beside a table may be anything.
        if matches!(blocks[index], Some(Block::Table(_))) && beside.len() < 3 {
            continue;
        }
        let Some(&first) = on
            .iter()
            .chain(&beside)
            .min()
            .filter(|_| is_behind || !beside.is_empty())
        else {
            continue;
        };
        let thing = match blocks[index].take() {
            Some(Block::Shown(shown)) => Thing::Shown(shown),
            Some(Block::Boxed(boxed)) => Thing::Boxed(*boxed),
            Some(Block::Table(table)) => Thing::Table(table),
            other => {
                blocks[index] = other;
                continue;
            }
        };
        let mut lines: Vec<&mut Line> = Vec::new();
        for (at, block) in blocks.iter_mut().enumerate() {
            if let Some(Block::Line(line)) = block {
                if at == first {
                    line.floats.push(Float {
                        thing: thing.clone(),
                        is_behind,
                        on_page: false,
                    });
                }
                if !is_behind && beside.contains(&at) {
                    lines.push(line);
                }
            }
        }
        // The room at the right ends where the longest line does, or as
        // far from the picture as Word leaves.
        let longest = lines.iter().filter(|line| line.x1 <= area.x0 + 2.0);
        let longest = longest.map(|line| line.x1).fold(f32::MIN, f32::max);
        let edge = if area.x0 - longest < 20.0 {
            longest
        } else {
            area.x0 - 9.0
        };
        let least = lines.iter().filter(|line| line.x0 >= area.x1 - 2.0);
        let least = least.map(|line| line.x0).fold(f32::MAX, f32::min);
        let start = least.min(area.x1 + 14.0);
        for line in lines {
            let aside = if line.x1 <= area.x0 + 2.0 {
                let aside = (sides.1 - edge).max(0.0);
                line.x1 += aside;
                aside
            } else {
                let aside = (start - sides.0).max(0.0);
                line.x0 -= aside;
                aside
            };
            line.aside += aside;
        }
    }
    blocks.into_iter().flatten().collect()
}

/// Makes one of pictures that stand beside one another.
fn side_by_side(blocks: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let (Some(Block::Shown(last)), Block::Shown(next)) = (out.last_mut(), &block) {
            let (a, b) = (last.area, next.area);
            let common = a.y1.min(b.y1) - a.y0.max(b.y0);
            let is_apart = |own: &Shown| own.area.x1 < b.x0 + 2.0 || own.area.x0 > b.x1 - 2.0;
            let is_row = common > a.height().min(b.height()) * 0.5
                && (last.beside.is_empty() && is_apart(last)
                    || !last.beside.is_empty() && last.beside.iter().all(is_apart));
            if is_row {
                if last.beside.is_empty() {
                    let first = last.clone();
                    last.beside.push(first);
                }
                last.beside.push(next.clone());
                last.beside.sort_by(|a, b| a.area.x0.total_cmp(&b.area.x0));
                last.area = a.join(&b);
                continue;
            }
        }
        out.push(block);
    }
    out
}

/// A frame around text as a table with one cell.
fn framed(boxed: Boxed) -> Table {
    let area = boxed.area;
    Table {
        grid: Grid {
            xs: vec![area.x0, area.x1],
            ys: vec![area.y0, area.y1],
            cells: vec![GridCell {
                rows: 0..1,
                columns: 0..1,
                fill: boxed.fill.filter(|color| *color != 0xFF_FFFF),
                lines: [true; 4],
            }],
            line: boxed.line,
        },
        cells: vec![boxed.lines],
        is_ruled: true,
        has_heading: false,
        margin: MARGIN,
        shown: Vec::new(),
    }
}

fn column_items(blocks: Vec<Block>, sides: (f32, f32), pitches: &Pitches) -> Vec<Item> {
    let blocks = side_by_side(take_floats(blocks, sides));
    let mut items = Vec::new();
    let mut lines = Vec::new();
    for block in blocks {
        let next = match block {
            Block::Line(line) => {
                lines.push(line);
                continue;
            }
            Block::Table(table) => Item::Table(table),
            Block::Shown(shown) => Item::Shown(shown),
            Block::Boxed(boxed) => Item::Table(Box::new(framed(*boxed))),
        };
        let paras = paragraphs(std::mem::take(&mut lines), sides, pitches);
        items.extend(paras.into_iter().map(Item::Para));
        items.push(next);
    }
    items.extend(
        paragraphs(lines, sides, pitches)
            .into_iter()
            .map(Item::Para),
    );
    items
}

/// Adds what is in a column, which starts below `above` if that is on the same
/// page, and says where it ends.
fn add_column(
    out: &mut Vec<Placed>,
    items: Vec<Item>,
    (page, section, sides): (usize, usize, (f32, f32)),
    (top, end): (f32, f32),
    above: Option<f32>,
) -> f32 {
    let mut before = above;
    let count = items.len();
    for (index, item) in items.into_iter().enumerate() {
        let bottom = item.bottom();
        // A heading at the start keeps the room above it.
        let from_top = || Some(item.top() - top).filter(|gap| out.is_empty() && *gap > 2.0);
        let is_top = before.is_none();
        let below_top = Some(item.top() - top).filter(|_| is_top);
        let gap = before.map_or_else(from_top, |before| Some(item.top() - before));
        before = Some(bottom);
        let is_first = index == 0;
        let rest = (index + 1 == count).then_some(end - bottom);
        let last = out
            .last_mut()
            .filter(|last| is_first && last.section == section);
        match (last.map(|last| (&mut last.item, &mut last.rest)), item) {
            (Some((Item::Para(last), below)), Item::Para(next)) if last.goes_on_with(&next) => {
                last.add(next);
                *below = rest;
            }
            (Some((Item::Table(last), below)), Item::Table(next)) if goes_on(last, &next) => {
                add_rows(last, *next);
                *below = rest;
            }
            (_, item) => out.push(Placed {
                item,
                page,
                section,
                sides,
                gap,
                from_top: below_top,
                rest,
            }),
        }
    }
    before.unwrap_or(0.0)
}

/// Whether a table at the top of a page belongs to the one above.
fn goes_on(last: &Table, next: &Table) -> bool {
    let (a, b) = (&last.grid.xs, &next.grid.xs);
    last.is_ruled == next.is_ruled
        && a.len() == b.len()
        && a.len() > 2
        && a.iter()
            .zip(b)
            .all(|(x, y)| ((x - a[0]) - (y - b[0])).abs() < 3.0)
}

fn row_text(table: &Table, row: usize) -> String {
    let cells = table.grid.cells.iter().zip(&table.cells);
    let own = cells.filter(|(cell, _)| cell.rows.start == row);
    let texts = own.flat_map(|(_, lines)| lines.iter().map(Line::text));
    texts.collect::<Vec<_>>().join("\t")
}

/// The cells of the last row of a table and of row `row` of its next part, by
/// pairs, if the end of the page divided one row into these two.
fn divided_row(last: &Table, next: &Table, row: usize) -> Option<Vec<(usize, usize)>> {
    let rows = last.grid.ys.len() - 1;
    let of = |table: &Table, rows: std::ops::Range<usize>| -> Vec<usize> {
        let cells = table.grid.cells.iter().enumerate();
        let own = cells.filter(|(_, cell)| cell.rows == rows);
        own.map(|(index, _)| index).collect()
    };
    let above = of(last, rows - 1..rows);
    let below = of(next, row..row + 1);
    let columns = |table: &Table, cells: &[usize]| -> Vec<std::ops::Range<usize>> {
        let cells = cells.iter().map(|cell| &table.grid.cells[*cell]);
        cells.map(|cell| cell.columns.clone()).collect()
    };
    let is_whole = columns(last, &above) == columns(next, &below)
        && columns(last, &above)
            .iter()
            .map(|own| own.len())
            .sum::<usize>()
            == last.grid.xs.len() - 1;
    if !is_whole {
        return None;
    }
    let pairs: Vec<(usize, usize)> = above.into_iter().zip(below).collect();
    let mut is_one = false;
    let mut has_empty = false;
    for (above, below) in &pairs {
        let (above, below) = (&last.cells[*above], &next.cells[*below]);
        let (Some(end), Some(start)) = (above.last(), below.first()) else {
            // What starts here is new.
            if !below.is_empty() {
                return None;
            }
            has_empty |= !above.is_empty();
            continue;
        };
        let start_text = start.text();
        if let (Some(a), Some(b)) = (end.mark(), start.mark()) {
            is_one |= a == b;
        } else if start_text.starts_with(char::is_lowercase)
            && !end.text().ends_with(['.', '!', '?'])
        {
            is_one = true;
        } else {
            return None;
        }
    }
    let has_marks = pairs
        .iter()
        .any(|(_, below)| next.cells[*below].iter().any(|line| line.mark().is_some()));
    (is_one && (has_marks || has_empty)).then_some(pairs)
}

fn add_rows(last: &mut Table, next: Table) {
    // The first row again at the top of each page.
    let first = row_text(last, 0);
    let is_heading = |cell: &crate::grid::GridCell| cell.rows == (0..1);
    let repeats = !first.trim().is_empty()
        && first == row_text(&next, 0)
        && next
            .grid
            .cells
            .iter()
            .filter(|c| c.rows.start == 0)
            .all(is_heading);
    let mut skip = usize::from(repeats);
    last.has_heading |= repeats;
    let rows = last.grid.ys.len() - 1;
    let mut next = next;
    // The next part may stand in another column.
    let right = last.grid.xs[0] - next.grid.xs[0];
    if right.abs() > 0.01 {
        next.move_right(right);
    }
    if let Some(pairs) = divided_row(last, &next, skip) {
        for (above, below) in pairs {
            let mut lines = std::mem::take(&mut next.cells[below]);
            let own = &mut last.cells[above];
            // As if they stood on one page.
            if let (Some(end), Some(first)) = (own.last(), lines.first()) {
                let down = end.y + end.size * 1.22 - first.y;
                for line in &mut lines {
                    line.y += down;
                    line.chunks.iter_mut().for_each(|chunk| chunk.y += down);
                }
            }
            own.append(&mut lines);
        }
        last.grid.ys[rows] += next.grid.ys[skip + 1] - next.grid.ys[skip];
        skip += 1;
    }
    let end = last.grid.ys[rows];
    let start = next.grid.ys[skip];
    let ys = next.grid.ys[skip + 1..].iter();
    last.grid.ys.extend(ys.map(|y| y - start + end));
    let mut shown = next.shown;
    for (index, (mut cell, lines)) in next.grid.cells.into_iter().zip(next.cells).enumerate() {
        if cell.rows.start < skip {
            continue;
        }
        let own = shown.extract_if(.., |own| own.0 == index);
        let at = last.cells.len();
        last.shown.extend(own.map(|(_, shown)| (at, shown)));
        cell.rows = cell.rows.start - skip + rows..cell.rows.end - skip + rows;
        last.grid.cells.push(cell);
        last.cells.push(lines);
    }
}

/// The paragraphs in a cell of a table.
pub fn cell_paragraphs(lines: &[Line], area: Area, margin: f32) -> Vec<Para> {
    let pitches = Pitches::of(std::iter::once(lines));
    paragraphs(
        lines.to_vec(),
        (area.x0 + margin, area.x1 - margin),
        &pitches,
    )
}
