//! What lies on a page: lines of text, tables and pictures, in columns.

use std::sync::Arc;

use crate::grid::{self, Grid, GridCell};
use crate::page::{Area, Extras, Letter, Look, Piece, Sheet, Shown};

/// Letters with one look.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub look: Arc<Look>,
    pub extras: Extras,
}

/// Text without a large gap in it.
#[derive(Clone, Debug)]
pub struct Chunk {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    pub runs: Vec<Run>,
    /// How wide the first word is: whether it had fit on the line before.
    pub first_word: f32,
    /// Where the second word starts: behind the label of a list.
    pub second_word: Option<f32>,
    /// The number of its paragraph in the structure of the file, below zero
    /// in a table.
    pub mark: Option<i64>,
    pub is_artifact: bool,
}

/// Text on one baseline.
#[derive(Clone, Debug)]
pub struct Line {
    pub chunks: Vec<Chunk>,
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub grid: Grid,
    /// The lines in each cell of the grid.
    pub cells: Vec<Vec<Line>>,
    /// Found by its lines, not only by how the text stands.
    pub is_ruled: bool,
    /// The first row comes again on each page.
    pub has_heading: bool,
}

#[derive(Clone, Debug)]
pub enum Block {
    Line(Line),
    Table(Box<Table>),
    Shown(Shown),
}

/// A part of the page with one or more columns.
#[derive(Clone, Debug)]
pub struct Band {
    /// The sides of each column, as far as there is text.
    pub columns: Vec<(f32, f32)>,
    pub blocks: Vec<Vec<Block>>,
}

impl Chunk {
    /// Whether there is a space between it and text that ends at `end`.
    pub fn is_apart(&self, end: f32) -> bool {
        self.x0 - end > self.size * 0.15
    }

    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }
}

impl Line {
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut end = 0.0;
        for chunk in &self.chunks {
            if !out.is_empty() && chunk.is_apart(end) {
                out.push(' ');
            }
            out.push_str(&chunk.text());
            end = chunk.x1;
        }
        out
    }

    pub fn area(&self) -> Area {
        Area {
            x0: self.x0,
            y0: self.y - self.size * 0.8,
            x1: self.x1,
            y1: self.y + self.size * 0.25,
        }
    }

    /// The paragraph that it is in, if the file says so. The label of a list
    /// may have a number of its own.
    pub fn mark(&self) -> Option<i64> {
        self.chunks.iter().rev().find_map(|chunk| chunk.mark)
    }

    pub fn is_artifact(&self) -> bool {
        self.chunks.iter().all(|chunk| chunk.is_artifact)
    }

    /// The parts of the line between large gaps.
    fn parts(&self) -> Vec<(f32, f32)> {
        let mut out: Vec<(f32, f32)> = Vec::new();
        for chunk in &self.chunks {
            match out.last_mut() {
                Some(last) if chunk.x0 - last.1 < self.size * 1.2 => last.1 = last.1.max(chunk.x1),
                _ => out.push((chunk.x0, chunk.x1)),
            }
        }
        out
    }
}

impl Block {
    pub fn area(&self) -> Area {
        match self {
            Self::Line(line) => line.area(),
            Self::Table(table) => table.grid.area(),
            Self::Shown(shown) => shown.area,
        }
    }
}

/// Everything on a page: ruled tables, and the lines and pictures outside of
/// them.
pub struct Parts {
    pub width: f32,
    pub height: f32,
    pub tables: Vec<Table>,
    pub lines: Vec<Line>,
    pub shown: Vec<Shown>,
    pub fills: Vec<(Area, u32)>,
}

pub fn parts(sheet: Sheet) -> Parts {
    let grids = grid::find(&sheet);
    let looks: Vec<Arc<Look>> = sheet.looks.iter().cloned().map(Arc::new).collect();
    let mut inside: Vec<Vec<Vec<Chunk>>> = grids
        .iter()
        .map(|grid| vec![Vec::new(); grid.cells.len()])
        .collect();
    let mut outside = Vec::new();
    for piece in &sheet.pieces {
        // The cell of each letter; one text may go over several of them.
        let place = |letter: &Letter| {
            let (x, y) = ((letter.x0 + letter.x1) / 2.0, piece.y - piece.size * 0.3);
            let (index, grid) = grids
                .iter()
                .enumerate()
                .find(|(_, grid)| grid.area().contains(x, y))?;
            let cell = grid
                .cells
                .iter()
                .position(|cell| grid.cell_area(cell).contains(x, y))?;
            Some((index, cell))
        };
        if grids
            .iter()
            .all(|grid| !grid.area().touches(&piece.area(), 0.0))
        {
            outside.extend(chunk(&sheet, &looks, piece, &piece.letters));
            continue;
        }
        let places: Vec<_> = piece.letters.iter().map(place).collect();
        let mut from = 0;
        for group in places.chunk_by(|a, b| a == b) {
            let letters = &piece.letters[from..from + group.len()];
            from += group.len();
            let chunk = chunk(&sheet, &looks, piece, letters);
            match group[0] {
                Some((table, cell)) => inside[table][cell].extend(chunk),
                None => outside.extend(chunk),
            }
        }
    }
    let tables = grids.into_iter().zip(inside).map(|(grid, cells)| Table {
        grid,
        cells: cells.into_iter().map(lines).collect(),
        is_ruled: true,
        has_heading: false,
    });
    // A grid without text is a drawing or a form.
    let tables: Vec<Table> = tables
        .filter(|table| table.cells.iter().filter(|cell| !cell.is_empty()).count() > 1)
        .collect();
    Parts {
        width: sheet.width,
        height: sheet.height,
        lines: lines(outside),
        tables,
        shown: sheet.shown,
        fills: sheet.fills,
    }
}

/// Letters as runs, with spaces where the file only leaves room.
fn chunk(sheet: &Sheet, looks: &[Arc<Look>], piece: &Piece, letters: &[Letter]) -> Option<Chunk> {
    let is_blank = |letter: &&Letter| sheet.str(letter).trim().is_empty();
    let blanks = letters.iter().take_while(is_blank).count();
    let letters = &letters[blanks..];
    let blanks = letters.iter().rev().take_while(is_blank).count();
    let letters = &letters[..letters.len() - blanks];
    let first = letters.first()?;
    let mut runs: Vec<Run> = Vec::new();
    let mut look = u16::MAX;
    let (mut x0, mut x1) = (first.x0, first.x1);
    let mut first_word = None;
    let mut second_word = None;
    for letter in letters {
        let text = sheet.str(letter);
        let needs_new =
            look != letter.look || runs.last().is_none_or(|run| run.extras != letter.extras);
        let is_space = text == " ";
        let gap = letter.x0 - x1;
        if first_word.is_none() && (is_space || text.contains(' ') || gap > piece.size * 0.18) {
            first_word = Some(x1 - first.x0);
        }
        if first_word.is_some() && second_word.is_none() && !text.trim().is_empty() {
            second_word = Some(letter.x0);
        }
        if let Some(run) = runs.last_mut()
            && gap > piece.size * 0.18
            && !is_space
            && !run.text.ends_with(' ')
        {
            run.text.push(' ');
        }
        x0 = x0.min(letter.x0);
        x1 = x1.max(letter.x1);
        if text.is_empty() {
            continue;
        }
        if needs_new {
            // A space may belong to either side.
            if let Some(run) = runs.last_mut().filter(|_| is_space) {
                run.text.push(' ');
                continue;
            }
            look = letter.look;
            runs.push(Run {
                text: text.to_string(),
                look: looks.get(usize::from(look))?.clone(),
                extras: letter.extras,
            });
        } else if let Some(run) = runs.last_mut() {
            run.text.push_str(text);
        }
    }
    if runs.is_empty() {
        return None;
    }
    Some(Chunk {
        x0,
        x1,
        y: piece.y,
        size: piece.size,
        runs,
        first_word: first_word.unwrap_or(x1 - x0),
        second_word,
        mark: piece.mark,
        is_artifact: piece.is_artifact,
    })
}

/// Puts text on common baselines into lines, from top to bottom.
pub fn lines(mut chunks: Vec<Chunk>) -> Vec<Line> {
    chunks.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut out: Vec<Line> = Vec::new();
    for chunk in chunks {
        match out.last_mut() {
            Some(line) if chunk.y - line.y < 0.22 * chunk.size.min(line.size) => {
                line.chunks.push(chunk);
            }
            _ => out.push(Line {
                x0: chunk.x0,
                x1: chunk.x1,
                y: chunk.y,
                size: chunk.size,
                chunks: vec![chunk],
            }),
        }
    }
    for line in &mut out {
        line.chunks.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // The baseline and size of most of the text.
        let widest = line.chunks.iter().max_by(|a, b| {
            let width = |chunk: &Chunk| chunk.x1 - chunk.x0;
            width(a).total_cmp(&width(b))
        });
        if let Some(widest) = widest {
            (line.y, line.size) = (widest.y, widest.size);
        }
        let ends = |f: fn(f32, f32) -> f32, from: f32| {
            let places = line.chunks.iter().flat_map(|chunk| [chunk.x0, chunk.x1]);
            places.fold(from, f)
        };
        (line.x0, line.x1) = (ends(f32::min, f32::MAX), ends(f32::max, f32::MIN));
    }
    out
}

/// Intervals that do not touch, from left to right.
#[derive(Clone, Default)]
struct Cover(Vec<(f32, f32)>);

impl Cover {
    fn with(&self, (mut x0, mut x1): (f32, f32), gap: f32) -> Cover {
        let mut out = Vec::with_capacity(self.0.len() + 1);
        for &(a, b) in &self.0 {
            if a < x1 + gap && x0 < b + gap {
                (x0, x1) = (x0.min(a), x1.max(b));
            } else {
                out.push((a, b));
            }
        }
        let at = out.partition_point(|part| part.0 < x0);
        out.insert(at, (x0, x1));
        Cover(out)
    }
}

/// Divides the page into parts with columns, and finds tables without lines.
pub fn bands(parts: Parts) -> Vec<Band> {
    let Parts {
        width,
        tables,
        lines,
        shown,
        fills,
        ..
    } = parts;
    // Parts of lines, tables and pictures from top to bottom.
    struct Item {
        area: Area,
        block: usize,
    }
    let mut blocks: Vec<Block> = Vec::new();
    blocks.extend(lines.into_iter().map(Block::Line));
    blocks.extend(
        tables
            .into_iter()
            .map(|table| Block::Table(Box::new(table))),
    );
    blocks.extend(shown.into_iter().map(Block::Shown));
    blocks.sort_by(|a, b| {
        let middle = |block: &Block| {
            let area = block.area();
            match block {
                Block::Line(line) => line.y,
                _ => area.y0 + 4.0,
            }
        };
        middle(a).total_cmp(&middle(b))
    });
    let mut items: Vec<Item> = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let area = block.area();
        match block {
            Block::Line(line) => items.extend(line.parts().into_iter().map(|(x0, x1)| Item {
                area: Area { x0, x1, ..area },
                block: index,
            })),
            _ => items.push(Item { area, block: index }),
        }
    }

    // Where columns start and end, as ranges of blocks.
    let mut found: Vec<(std::ops::Range<usize>, Vec<(f32, f32)>)> = Vec::new();
    let mut start = 0;
    while start < items.len() && items.len() < 5000 {
        let mut cover = Cover::default();
        let mut end = start;
        for (index, item) in items.iter().enumerate().skip(start) {
            let next = cover.with((item.area.x0, item.area.x1), 9.0);
            if next.0.len() < cover.0.len() && cover.0.len() > 1 && next.0.len() < 2 {
                break;
            }
            let is_wide = |part: &(f32, f32)| part.1 - part.0 > width * 0.55;
            if next.0.len() == 1 && next.0.iter().any(is_wide) {
                break;
            }
            cover = next;
            end = index + 1;
        }
        // Whole lines only.
        while end > start && end < items.len() && items[end].block == items[end - 1].block {
            end -= 1;
        }
        let is_columns = cover.0.len() > 1 && cover.0.len() <= 6 && {
            cover.0.iter().all(|&(x0, x1)| {
                let own = items[start..end]
                    .iter()
                    .filter(|item| item.area.x0 >= x0 - 1.0 && item.area.x1 <= x1 + 1.0);
                let widths: Vec<f32> = own.map(|item| item.area.width()).collect();
                let long = widths.iter().filter(|w| **w > (x1 - x0) * 0.7).count();
                widths.len() >= 4 && x1 - x0 > width * 0.12 && long * 5 >= widths.len() * 3
            })
        };
        if is_columns {
            found.push((items[start].block..items[end - 1].block + 1, cover.0));
            start = end;
        } else {
            let block = items[start].block;
            while start < items.len() && items[start].block == block {
                start += 1;
            }
        }
    }

    let mut out = Vec::new();
    let mut blocks = blocks.into_iter().enumerate();
    let mut found = found.into_iter().peekable();
    let mut single: Vec<Block> = Vec::new();
    let finish = |single: &mut Vec<Block>, out: &mut Vec<Band>| {
        if single.is_empty() {
            return;
        }
        let areas = single.iter().map(Block::area).reduce(|a, b| a.join(&b));
        let area = areas.map_or((0.0, width), |area| (area.x0, area.x1));
        out.push(Band {
            columns: vec![area],
            blocks: vec![with_tables(std::mem::take(single), &fills)],
        });
    };
    while let Some((index, block)) = blocks.next() {
        let Some((range, columns)) = found.next_if(|found| found.0.start == index) else {
            single.push(block);
            continue;
        };
        finish(&mut single, &mut out);
        let mut parted: Vec<Vec<Block>> = vec![Vec::new(); columns.len()];
        let column = |x: f32| columns.iter().rposition(|c| c.0 - 2.0 <= x).unwrap_or(0);
        let rest = blocks
            .by_ref()
            .take(range.len() - 1)
            .map(|(_, block)| block);
        for block in std::iter::once(block).chain(rest) {
            match block {
                Block::Line(line) => {
                    let mut own: Vec<Vec<Chunk>> = vec![Vec::new(); columns.len()];
                    for chunk in line.chunks {
                        own[column(chunk.x0)].push(chunk);
                    }
                    for (to, own) in parted.iter_mut().zip(own) {
                        to.extend(lines_of_row(own).map(Block::Line));
                    }
                }
                other => {
                    let at = column(other.area().x0);
                    parted[at].push(other);
                }
            }
        }
        let blocks = parted.into_iter().map(|part| with_tables(part, &fills));
        out.push(Band {
            blocks: blocks.collect(),
            columns,
        });
    }
    finish(&mut single, &mut out);
    out
}

fn lines_of_row(chunks: Vec<Chunk>) -> impl Iterator<Item = Line> {
    lines(chunks).into_iter()
}

/// Makes tables of lines whose parts stand below one another.
fn with_tables(blocks: Vec<Block>, fills: &[(Area, u32)]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut row: Vec<Line> = Vec::new();
    let flush = |row: &mut Vec<Line>, out: &mut Vec<Block>| {
        let mut rest = std::mem::take(row).into_iter();
        while !rest.as_slice().is_empty() {
            let lines = rest.as_slice();
            match aligned(lines) {
                Some((count, columns)) => {
                    let lines: Vec<Line> = rest.by_ref().take(count).collect();
                    out.push(Block::Table(Box::new(aligned_table(
                        lines, &columns, fills,
                    ))));
                }
                None => out.extend(rest.next().map(Block::Line)),
            }
        }
    };
    for block in blocks {
        match block {
            Block::Line(line) => row.push(line),
            other => {
                flush(&mut row, &mut out);
                out.push(other);
            }
        }
    }
    flush(&mut row, &mut out);
    out
}

/// Whether the first lines are a table: how many, and its columns.
fn aligned(lines: &[Line]) -> Option<(usize, Vec<(f32, f32)>)> {
    let mut cover = Cover::default();
    let mut best = None;
    let mut full = 0;
    let mut most = 0;
    for (index, line) in lines.iter().enumerate().take(5000) {
        let parts = line.parts();
        // Parts in one paragraph are parted by tabs. Word marks the cells of
        // a table without lines as paragraphs too, but each as its own.
        let mark = line.mark();
        let is_one = parts.len() > 1 && line.chunks.iter().all(|chunk| chunk.mark == mark);
        if is_one && mark.is_some_and(|mark| mark > 0) {
            break;
        }
        if index == 0 && parts.len() < 2 {
            return None;
        }
        let previous = index.checked_sub(1).map(|index| &lines[index]);
        if previous.is_some_and(|before| line.y - before.y > line.size.max(before.size) * 4.0) {
            break;
        }
        let gap = line.size * 0.7;
        let next = parts
            .iter()
            .fold(cover.clone(), |cover, p| cover.with(*p, gap));
        // Every part has a column of its own, and no columns grow together.
        if next.0.len() < cover.0.len().max(2) || next.0.len() < parts.len() {
            break;
        }
        let known = cover.0.len();
        cover = next;
        if parts.len() >= 2 {
            full += 1;
            most = most.max(parts.len());
            // One row with new columns between others is no reason to stop.
            if known > 0 && cover.0.len() > known + 2 {
                break;
            }
            if full >= 3 || full == 2 && most >= 3 {
                best = Some((index + 1, cover.0.clone()));
            }
        }
    }
    let (count, columns) = best?;
    let lines = &lines[..count];
    // Labels of a list are no column.
    let labels = lines.iter().filter(|line| {
        let first = line.chunks.first().map(Chunk::text).unwrap_or_default();
        crate::lists::label(&first).is_some()
    });
    if columns.len() == 2 && labels.count() * 2 > lines.len() {
        return None;
    }
    // In a table most rows have most columns.
    let filled: usize = lines.iter().map(|line| line.parts().len()).sum();
    if filled * 2 < columns.len() * count {
        return None;
    }
    // Text with a page number or date at the right end.
    let is_filler = |line: &Line| line.text().contains("....") || line.text().contains(". . .");
    if lines.iter().filter(|line| is_filler(line)).count() * 2 > lines.len() {
        return None;
    }
    Some((count, columns))
}

fn aligned_table(lines: Vec<Line>, columns: &[(f32, f32)], fills: &[(Area, u32)]) -> Table {
    // The edges are half way between the columns.
    let first = lines[0].area();
    let bottom = lines[lines.len() - 1].area().y1;
    let mut xs = vec![columns[0].0 - 5.4];
    xs.extend(columns.windows(2).map(|pair| {
        // Left aligned text starts at its column.
        let start = pair[1].0 - 5.4;
        start.max((pair[0].1 + pair[1].0) / 2.0)
    }));
    xs.push(columns[columns.len() - 1].1 + 5.4);
    let mut ys = vec![first.y0];
    let mut rows: Vec<Vec<Line>> = Vec::new();
    for line in lines {
        // A line with only some of the columns may go on with the row above.
        let goes_on = rows.last().is_some_and(|row: &Vec<Line>| {
            let above = &row[row.len() - 1];
            let parts = line.parts();
            let starts_first = parts[0].0 < columns[0].1;
            parts.len() == 1 && !starts_first && line.y - above.y < line.size * 1.5
        });
        match rows.last_mut() {
            Some(row) if goes_on => row.push(line),
            above => {
                if let Some(above) = above {
                    let above = above[above.len() - 1].area().y1;
                    ys.push((above + line.area().y0) / 2.0);
                }
                rows.push(vec![line]);
            }
        }
    }
    ys.push(bottom);
    let mut cells = Vec::new();
    let mut texts = Vec::new();
    for (row, own) in rows.into_iter().enumerate() {
        let mut parted: Vec<Vec<Chunk>> = vec![Vec::new(); columns.len()];
        for chunk in own.into_iter().flat_map(|line| line.chunks) {
            let middle = (chunk.x0 + chunk.x1) / 2.0;
            let column = columns.iter().rposition(|c| c.0 - 0.5 <= middle);
            parted[column.unwrap_or(0)].push(chunk);
        }
        for (column, chunks) in parted.into_iter().enumerate() {
            cells.push(GridCell {
                rows: row..row + 1,
                columns: column..column + 1,
                fill: None,
                lines: [false; 4],
            });
            texts.push(self::lines(chunks));
        }
    }
    let mut grid = Grid {
        xs,
        ys,
        cells,
        line: None,
    };
    grid::add_fills(&mut grid, fills);
    Table {
        grid,
        cells: texts,
        is_ruled: false,
        has_heading: false,
    }
}
