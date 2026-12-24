//! What lies on a page: lines of text, tables and pictures, in columns.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::grid::{self, Grid, GridCell};
use crate::page::{Area, Extras, Letter, Look, Piece, Rule, Sheet, Shown, is_pale, turned};

/// The room at the sides of a cell that Word leaves, in points.
pub const MARGIN: f32 = 5.4;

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
    /// Pictures and boxes that it goes around or lies on.
    pub floats: Vec<Float>,
    /// A long line drawn right below it.
    pub rule: Option<Rule>,
    /// One above it that is no other text's.
    pub over: Option<Rule>,
    /// The colour of a band behind it.
    pub fill: Option<u32>,
    /// How much wider it counts than it is, for what stands beside it.
    pub aside: f32,
}

/// Text in a frame.
#[derive(Clone, Debug)]
pub struct Boxed {
    pub area: Area,
    /// The width and colour of the frame.
    pub line: Option<(f32, u32)>,
    pub fill: Option<u32>,
    /// Their places are those before the box is turned.
    pub lines: Vec<Line>,
    pub inner: Area,
    /// Clockwise, in degrees.
    pub turn: i16,
}

#[derive(Clone, Debug)]
pub enum Thing {
    Shown(Shown),
    Boxed(Boxed),
    Table(Box<Table>),
}

impl Thing {
    pub fn area(&self) -> Area {
        match self {
            Self::Shown(shown) => shown.area,
            Self::Boxed(boxed) => boxed.area,
            Self::Table(table) => table.grid.area(),
        }
    }
}

/// Something that is not in the line.
#[derive(Clone, Debug)]
pub struct Float {
    pub thing: Thing,
    /// The text lies on it; else it goes around.
    pub is_behind: bool,
    /// It has a place on the page, whatever the text does.
    pub on_page: bool,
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
    /// The room between the sides of a cell and its text.
    pub margin: f32,
    /// Pictures in cells, by the index of the cell.
    pub shown: Vec<(usize, Shown)>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Line(Line),
    Boxed(Box<Boxed>),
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

impl Table {
    /// Moves it with all that is in it.
    pub fn move_right(&mut self, by: f32) {
        self.grid.xs.iter_mut().for_each(|x| *x += by);
        for line in self.cells.iter_mut().flatten() {
            line.move_right(by);
        }
        for (_, shown) in &mut self.shown {
            shown.area.x0 += by;
            shown.area.x1 += by;
        }
    }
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
    pub fn move_right(&mut self, by: f32) {
        self.x0 += by;
        self.x1 += by;
        for chunk in &mut self.chunks {
            chunk.x0 += by;
            chunk.x1 += by;
            chunk.second_word = chunk.second_word.map(|x| x + by);
        }
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut end = 0.0;
        for chunk in &self.chunks {
            if !out.is_empty() && chunk.is_apart(end) {
                out.push(' ');
            }
            out.push_str(&chunk.text());
            // A small part below the others may end before them.
            end = chunk.x1.max(end);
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
    /// or a box at the end may have a number of its own.
    pub fn mark(&self) -> Option<i64> {
        let marked = self.chunks.iter().filter(|chunk| chunk.mark.is_some());
        let widest = marked.max_by(|a, b| (a.x1 - a.x0).total_cmp(&(b.x1 - b.x0)));
        widest.and_then(|chunk| chunk.mark)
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
            Self::Boxed(boxed) => boxed.area,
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
    pub boxes: Vec<Boxed>,
    /// Lines across that are no part of a table or frame.
    pub rules: Vec<Rule>,
    /// Where the footnotes start and end that were taken out.
    pub notes: Option<(f32, f32)>,
    /// Turned text, and drawings below the text: things with a place on the
    /// page.
    pub fixed: Vec<Float>,
    pub background: Option<u32>,
}

/// Cells whose lines between columns are left out, though each column has a
/// text of its own.
fn part_cells(sheet: &Sheet, grid: &mut Grid) {
    let is_wide = |cell: &GridCell| cell.columns.len() > 1;
    if !grid.cells.iter().any(is_wide) {
        return;
    }
    let mut out = Vec::with_capacity(grid.cells.len());
    for cell in &grid.cells {
        let area = grid.cell_area(cell);
        let inside =
            |piece: &&Piece| area.contains((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
        let own: Vec<(f32, f32)> = if is_wide(cell) {
            let own = sheet.pieces.iter().filter(inside);
            own.map(|piece| (piece.x0, piece.x1)).collect()
        } else {
            Vec::new()
        };
        let mut edges = vec![cell.columns.start];
        edges.extend((cell.columns.start + 1..cell.columns.end).filter(|edge| {
            let x = grid.xs[*edge];
            own.iter()
                .all(|piece| piece.1 < x + 1.0 || piece.0 > x - 1.0)
        }));
        edges.push(cell.columns.end);
        let has_text = |pair: &[usize]| {
            let (x0, x1) = (grid.xs[pair[0]], grid.xs[pair[1]]);
            let mut own = own.iter();
            own.any(|piece| (x0..x1).contains(&((piece.0 + piece.1) / 2.0)))
        };
        if edges.len() < 3 || !edges.windows(2).all(has_text) {
            out.push(cell.clone());
            continue;
        }
        let count = edges.len() - 1;
        out.extend(edges.windows(2).enumerate().map(|(index, pair)| GridCell {
            columns: pair[0]..pair[1],
            lines: [
                cell.lines[0],
                cell.lines[1] && index == 0,
                cell.lines[2],
                cell.lines[3] && index + 1 == count,
            ],
            ..cell.clone()
        }));
    }
    grid.cells = out;
}

/// Parts cells with two texts beside one another whose lines stand at
/// different heights: in one cell they would be mixed.
fn part_texts(sheet: &Sheet, grid: &mut Grid) {
    let mut index = 0;
    while index < grid.cells.len() && grid.xs.len() < 40 {
        let area = grid.cell_area(&grid.cells[index]);
        index += 1;
        let inside = sheet
            .pieces
            .iter()
            .filter(|piece| area.contains((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3));
        let own: Vec<&Piece> = inside.collect();
        if own.len() < 4 {
            continue;
        }
        let cover = own.iter().fold(Cover::default(), |cover, piece| {
            cover.with((piece.x0, piece.x1), 9.0)
        });
        let [first, second, ..] = cover.0[..] else {
            continue;
        };
        let (left, right): (Vec<&Piece>, Vec<&Piece>) =
            own.into_iter().partition(|piece| piece.x0 < second.0 - 0.1);
        let is_word = |piece: &&&Piece| {
            let letters = piece.letters.iter().flat_map(|l| sheet.str(l).chars());
            letters.filter(|c| c.is_alphabetic()).count() > 2
        };
        // A line of its own beside no other: labels of lists have none.
        let is_alone = |piece: &&&Piece| right.iter().all(|other| (other.y - piece.y).abs() > 1.5);
        let words = left.iter().filter(is_word);
        if words.clone().count() < 2 || words.filter(is_alone).count() == 0 || right.len() < 2 {
            continue;
        }
        let edge = grid.split((first.1 + second.0) / 2.0);
        let cell = &mut grid.cells[index - 1];
        let mut next = cell.clone();
        cell.columns.end = edge;
        cell.lines[3] = false;
        next.columns.start = edge;
        next.lines[1] = false;
        grid.cells.insert(index, next);
    }
}

pub fn parts(mut sheet: Sheet) -> Parts {
    let mut grids = grid::find(&sheet);
    for grid in &mut grids {
        part_cells(&sheet, grid);
        part_texts(&sheet, grid);
        grid::add_fills(grid, &sheet.fills);
    }
    let frames = grid::frames(&sheet, &grids);
    let rules: Vec<Rule> = grid::joined(&sheet.across)
        .into_iter()
        .filter(|rule| {
            let x = (rule.from + rule.to) / 2.0;
            let is_in = |area: Area| {
                (area.x0 - 1.0..=area.x1 + 1.0).contains(&x)
                    && (area.y0 - 1.0..=area.y1 + 1.0).contains(&rule.at)
            };
            !grids.iter().any(|grid| is_in(grid.area()))
                && !frames.iter().any(|frame| is_in(frame.0))
        })
        .collect();
    let mut boxed: Vec<Vec<Chunk>> = vec![Vec::new(); frames.len()];
    let looks: Vec<Arc<Look>> = sheet.looks.iter().cloned().map(Arc::new).collect();
    let mut inside: Vec<Vec<Vec<Chunk>>> = grids
        .iter()
        .map(|grid| vec![Vec::new(); grid.cells.len()])
        .collect();
    let mut outside = Vec::new();
    for piece in &sheet.pieces {
        let (x, y) = ((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
        if let Some(frame) = frames.iter().position(|frame| frame.0.contains(x, y)) {
            boxed[frame].extend(chunk(&sheet, &looks, piece, &piece.letters));
            continue;
        }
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
        margin: MARGIN,
        shown: Vec::new(),
    });
    // A grid without text is a drawing or a form.
    let mut tables: Vec<Table> = tables
        .filter(|table| table.cells.iter().filter(|cell| !cell.is_empty()).count() > 1)
        .collect();
    let mut shown = std::mem::take(&mut sheet.shown);
    for table in &mut tables {
        table.margin = margin_of(table);
        let around = table.grid.area();
        shown.retain(|shown| {
            let area = shown.area;
            let (x, y) = ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
            if !around.contains(x, y) || area.width() > around.width() * 0.95 {
                return true;
            }
            let mut cells = table.grid.cells.iter();
            let cell = cells.position(|cell| table.grid.cell_area(cell).contains(x, y));
            let is_in = cell.is_some_and(|cell| {
                area.width() < table.grid.cell_area(&table.grid.cells[cell]).width() + 4.0
            });
            if let Some(cell) = cell.filter(|_| is_in) {
                table.shown.push((cell, shown.clone()));
            }
            !is_in
        });
    }
    let boxes = frames.into_iter().zip(boxed);
    let boxes = boxes.filter(|(_, own)| !own.is_empty());
    let boxes = boxes.map(|((area, line, fill), own)| Boxed {
        area,
        line: Some(line),
        fill,
        lines: lines(own),
        inner: area,
        turn: 0,
    });
    let turned = turned_text(&sheet, &looks).into_iter();
    let turned = turned.map(|boxed| {
        let mut runs = boxed.lines.iter().flat_map(|line| &line.chunks);
        let look = runs.next().and_then(|chunk| chunk.runs.first());
        let is_stamp = look.is_some_and(|run| run.look.size >= 30.0 && is_pale(run.look.color));
        Float {
            thing: Thing::Boxed(boxed),
            is_behind: is_stamp,
            on_page: true,
        }
    });
    let mut fixed: Vec<Float> = turned.collect();
    // So have ornaments that reach the edge of the paper.
    let page = (sheet.width, sheet.height);
    let is_fixed = |shown: &Shown| {
        let area = shown.area;
        let is_at_edge =
            area.x0 < 2.0 || area.y0 < 2.0 || area.x1 > page.0 - 2.0 || area.y1 > page.1 - 2.0;
        let is_page = area.width() * area.height() > page.0 * page.1 * 0.5;
        shown.is_under || is_at_edge && !is_page
    };
    let (under, others): (Vec<Shown>, Vec<Shown>) = shown.into_iter().partition(is_fixed);
    shown = others;
    fixed.extend(under.into_iter().map(|shown| Float {
        thing: Thing::Shown(shown),
        is_behind: true,
        on_page: true,
    }));
    let mut lines = lines(outside);
    let half = sheet.width * 0.5;
    for line in &mut lines {
        let area = line.area();
        let far = line.size * 0.28..line.size * 2.2;
        let own = rules.iter().filter(|rule| {
            rule.to - rule.from > half
                && rule.from < area.x1
                && rule.to > area.x0
                && far.contains(&(rule.at - line.y))
        });
        line.rule = own.min_by(|a, b| a.at.total_cmp(&b.at)).copied();
        let middle = line.y - line.size * 0.3;
        let behind = sheet.fills.iter().rev().find(|(fill, color)| {
            (fill.width() > half || *color == 0xFF_FFFF)
                && fill.x0 < area.x0 + 1.0
                && fill.x1 > area.x1 - 1.0
                && (fill.y0..=fill.y1).contains(&middle)
        });
        let color = behind.map(|fill| fill.1);
        line.fill = color.filter(|color| *color != 0xFF_FFFF);
    }
    // A line stands below one text only.
    for index in 1..lines.len() {
        if lines[index].rule.is_some() && lines[index].rule == lines[index - 1].rule {
            lines[index - 1].rule = None;
        }
    }
    // A line below no text belongs to the one that follows.
    for rule in rules.iter().filter(|rule| rule.to - rule.from > half) {
        if lines.iter().any(|line| line.rule.as_ref() == Some(rule)) {
            continue;
        }
        let below = lines.iter_mut().find(|line| line.y > rule.at);
        if let Some(line) = below.filter(|line| line.y - line.size - rule.at < line.size * 3.0) {
            line.over = Some(*rule);
        }
    }
    Parts {
        width: sheet.width,
        height: sheet.height,
        lines,
        tables,
        shown,
        fills: sheet.fills,
        boxes: boxes.collect(),
        rules,
        notes: None,
        fixed,
        background: sheet.background,
    }
}

/// The least room that the texts of a table leave at the sides of their cells.
fn margin_of(table: &Table) -> f32 {
    let cells = table.grid.cells.iter().zip(&table.cells);
    let rooms = cells.flat_map(|(cell, lines)| {
        let area = table.grid.cell_area(cell);
        lines
            .iter()
            .flat_map(move |line| [line.x0 - area.x0, area.x1 - line.x1])
    });
    let least = rooms.fold(MARGIN, f32::min);
    // A little less, as other fonts are never quite as wide.
    if least > MARGIN - 0.9 {
        MARGIN
    } else {
        ((least - 0.4) * 2.0).round().max(0.0) / 2.0
    }
}

/// Turned text in boxes: lines beside one another are in one.
fn turned_text(sheet: &Sheet, looks: &[Arc<Look>]) -> Vec<Boxed> {
    let mut by_turn: BTreeMap<i16, Vec<Chunk>> = BTreeMap::new();
    for piece in &sheet.turned {
        let own = by_turn.entry(piece.turn).or_default();
        own.extend(chunk(sheet, looks, piece, &piece.letters));
    }
    let mut out: Vec<Boxed> = Vec::new();
    for (turn, chunks) in by_turn {
        let mut groups: Vec<Vec<Line>> = Vec::new();
        for line in lines(chunks) {
            let near = groups.iter_mut().find(|group| {
                let above = &group[group.len() - 1];
                line.y - above.y < line.size.max(above.size) * 1.8
                    && line.x0 < above.x1
                    && line.x1 > above.x0
            });
            match near {
                Some(group) => group.push(line),
                None => groups.push(vec![line]),
            }
        }
        for lines in groups {
            let areas = lines.iter().map(|line| Area {
                y0: line.y - line.size,
                y1: line.y + line.size * 0.3,
                ..line.area()
            });
            let Some(inner) = areas.reduce(|a, b| a.join(&b)) else {
                continue;
            };
            let (x, y) = ((inner.x0 + inner.x1) / 2.0, (inner.y0 + inner.y1) / 2.0);
            let (x, y) = turned(x, y, -turn);
            // Room for letters that another font makes a little wider.
            let (w, h) = (inner.width() * 0.52 + 2.0, inner.height() / 2.0);
            out.push(Boxed {
                area: Area {
                    x0: x - w,
                    y0: y - h,
                    x1: x + w,
                    y1: y + h,
                },
                line: None,
                fill: None,
                lines,
                inner,
                turn,
            });
        }
    }
    out
}

/// Letters as runs, with spaces where the file only leaves room.
fn chunk(sheet: &Sheet, looks: &[Arc<Look>], piece: &Piece, letters: &[Letter]) -> Option<Chunk> {
    let is_blank = |letter: &&Letter| sheet.is_space(letter);
    let blanks = letters.iter().take_while(is_blank).count();
    let letters = &letters[blanks..];
    let blanks = letters.iter().rev().take_while(is_blank).count();
    let letters = &letters[..letters.len() - blanks];
    let first = letters.first()?;
    let mut runs: Vec<Run> = Vec::new();
    let mut look = u16::MAX;
    let (mut x0, mut x1) = (first.x0, first.x1);
    // What is wide between letters that stand apart is wider still.
    let space = piece.size * 0.18 + f32::from(first.extras.spacing.max(0)) / 20.0;
    let mut first_word = None;
    let mut second_word = None;
    for letter in letters {
        let text = sheet.str(letter);
        let needs_new =
            look != letter.look || runs.last().is_none_or(|run| run.extras != letter.extras);
        let is_space = text == " ";
        let gap = letter.x0 - x1;
        if first_word.is_none() && (is_space || text.contains(' ') || gap > space) {
            first_word = Some(x1 - first.x0);
        }
        if first_word.is_some() && second_word.is_none() && !text.trim().is_empty() {
            second_word = Some(letter.x0);
        }
        if let Some(run) = runs.last_mut()
            && gap > space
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
                floats: Vec::new(),
                rule: None,
                over: None,
                fill: None,
                aside: 0.0,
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

/// A part of a line, a table or a picture.
struct Item {
    area: Area,
    block: usize,
}

/// The columns of a page with two texts beside one another whose lines do not
/// stand at the same heights, as in a curriculum vitae: their lines may be
/// short, and have gaps.
fn two_sides(items: &[Item], cover: &Cover, width: f32, rules: &[Rule]) -> Option<[(f32, f32); 2]> {
    let (first, last) = (cover.0.first()?, cover.0.last()?);
    let gaps = cover.0.windows(2).map(|pair| (pair[0].1, pair[1].0));
    let is_wide = |gap: &(f32, f32)| {
        gap.1 - gap.0 >= 12.0 && gap.0 - first.0 > width * 0.15 && last.1 - gap.1 > width * 0.15
    };
    let gap = gaps
        .filter(is_wide)
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))?;
    let mut blocks = [BTreeSet::new(), BTreeSet::new()];
    let mut areas: [Option<Area>; 2] = [None; 2];
    let mut ends: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
    for item in items {
        let side = usize::from(item.area.x0 > gap.0);
        blocks[side].insert(item.block);
        ends[side].push(item.area.y1);
        areas[side] = Some(areas[side].map_or(item.area, |area| area.join(&item.area)));
    }
    let [Some(left), Some(right)] = areas else {
        return None;
    };
    let common = left.y1.min(right.y1) - left.y0.max(right.y0);
    // Rows of a table stand at about the same heights.
    let is_level = |end: &&f32| ends[1].iter().any(|other| (*end - other).abs() < 2.5);
    let is_table = ends[0].iter().filter(is_level).count() * 3 > ends[0].len() * 2;
    let shared = blocks[0].intersection(&blocks[1]).count();
    let across = rules.iter().filter(|rule| {
        rule.from < gap.0 && rule.to > gap.1 && (left.y0..left.y1).contains(&rule.at)
    });
    let is_table = is_table || across.count() > 1;
    let least = blocks[0].len().min(blocks[1].len());
    let is_two = least >= 5
        && !is_table
        && shared * 2 < least
        && common > left.height().min(right.height()) * 0.6;
    is_two.then_some([(first.0, gap.0), (gap.1, last.1)])
}

/// Divides the page into parts with columns, and finds tables without lines.
pub fn bands(parts: Parts) -> Vec<Band> {
    let Parts {
        width,
        tables,
        lines,
        shown,
        fills,
        boxes,
        rules,
        ..
    } = parts;
    let mut blocks: Vec<Block> = Vec::new();
    blocks.extend(lines.into_iter().map(Block::Line));
    blocks.extend(
        tables
            .into_iter()
            .map(|table| Block::Table(Box::new(table))),
    );
    blocks.extend(shown.into_iter().map(Block::Shown));
    blocks.extend(boxes.into_iter().map(|own| Block::Boxed(Box::new(own))));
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
    type Columns = Vec<(f32, f32)>;
    let mut found: Vec<(std::ops::Range<usize>, Columns)> = Vec::new();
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
        let sides = two_sides(&items[start..end], &cover, width, &rules);
        let is_columns = sides.is_none() && cover.0.len() > 1 && cover.0.len() <= 6 && {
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
        } else if let Some(sides) = sides {
            found.push((items[start].block..items[end - 1].block + 1, sides.to_vec()));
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
            blocks: vec![with_tables(std::mem::take(single), &fills, &rules)],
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
                    let is_one = own.iter().filter(|own| !own.is_empty()).count() == 1;
                    for (to, own) in parted.iter_mut().zip(own) {
                        to.extend(self::lines(own).into_iter().map(|mut own| {
                            own.fill = line.fill;
                            own.rule = line.rule.filter(|_| is_one);
                            if own.rule.is_none() && own.chunks.len() == 1 {
                                own.rule = rule_below(&own, &rules);
                            }
                            Block::Line(own)
                        }));
                    }
                }
                other => {
                    let at = column(other.area().x0);
                    parted[at].push(other);
                }
            }
        }
        let blocks = parted
            .into_iter()
            .map(|part| with_tables(part, &fills, &rules));
        out.push(Band {
            blocks: blocks.collect(),
            columns,
        });
    }
    finish(&mut single, &mut out);
    out
}

/// The line below a heading in a column, longer than the text itself.
fn rule_below(line: &Line, rules: &[Rule]) -> Option<Rule> {
    let near = line.size * 0.28..line.size * 1.2;
    let mut own = rules.iter().filter(|rule| {
        (rule.from - line.x0).abs() < 4.0
            && rule.to - rule.from > ((line.x1 - line.x0) * 1.15).max(80.0)
            && near.contains(&(rule.at - line.y))
    });
    own.next().copied()
}

/// Makes tables of lines whose parts stand below one another.
fn with_tables(blocks: Vec<Block>, fills: &[(Area, u32)], rules: &[Rule]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut row: Vec<Line> = Vec::new();
    // Where most lines start.
    let left = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Line(line) => Some(line.x0),
            _ => None,
        })
        .fold(f32::MAX, f32::min);
    let flush = |row: &mut Vec<Line>, out: &mut Vec<Block>| {
        let mut rest = std::mem::take(row).into_iter();
        while !rest.as_slice().is_empty() {
            let lines = rest.as_slice();
            let found = aligned(lines)
                .map(|(count, columns)| (ruled_count(&lines[..count], &columns, rules), columns));
            match found {
                Some((count, columns)) if !is_tabbed(&lines[..count], left, rules) => {
                    let lines: Vec<Line> = rest.by_ref().take(count).collect();
                    let table = aligned_table(lines, &columns, fills, rules);
                    // Its first line is none of the text above.
                    if let Some(Block::Line(above)) = out.last_mut()
                        && let Some(rule) = above.rule
                        && rule.at > table.grid.ys[0] - 1.0
                    {
                        above.rule = None;
                    }
                    out.push(Block::Table(Box::new(table)));
                }
                Some((count, _)) => out.extend(rest.by_ref().take(count).map(Block::Line)),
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
    // The last line of a table is none above the text that follows.
    let mut end = f32::MIN;
    for block in &mut out {
        match block {
            Block::Table(table) => end = table.grid.area().y1,
            Block::Line(line) => line.over = line.over.filter(|rule| rule.at > end + 1.0),
            _ => {}
        }
    }
    out
}

/// How many of the lines are in a table with lines across: it ends at the last
/// of these.
fn ruled_count(lines: &[Line], columns: &[(f32, f32)], rules: &[Rule]) -> usize {
    let (left, right) = (columns[0].0, columns[columns.len() - 1].1);
    let top = lines[0].area().y0 - 14.0;
    let bottom = lines[lines.len() - 1].area().y1 + 14.0;
    let own = rules.iter().filter(|rule| {
        (top..bottom).contains(&rule.at)
            && rule.to.min(right) - rule.from.max(left) > (right - left) * 0.6
    });
    let ends: Vec<f32> = own.map(|rule| rule.at).collect();
    let end = ends.iter().copied().fold(f32::MIN, f32::max);
    let count = lines.iter().take_while(|line| line.y < end).count();
    // One line below the head says nothing about the end.
    if ends.len() > 1 && count > 2 {
        count
    } else {
        lines.len()
    }
}

/// Whether a few lines with gaps are text with tabs: it starts where all
/// text does, and nothing is drawn around it.
fn is_tabbed(lines: &[Line], left: f32, rules: &[Rule]) -> bool {
    let (first, last) = (lines[0].area(), lines[lines.len() - 1].area());
    let mut near = rules.iter();
    let has_rule = near.any(|rule| (first.y0 - 6.0..last.y1 + 8.0).contains(&rule.at));
    // The structure of the file knows better.
    let is_known = lines.iter().any(|line| line.mark().is_some());
    lines.len() <= 4 && !is_known && !has_rule && lines.iter().all(|line| line.x0 < left + 0.6)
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

fn aligned_table(
    lines: Vec<Line>,
    columns: &[(f32, f32)],
    fills: &[(Area, u32)],
    rules: &[Rule],
) -> Table {
    let first = lines[0].area();
    let bottom = lines[lines.len() - 1].area().y1;
    let (left, right) = (columns[0].0, columns[columns.len() - 1].1);
    // Lines across the table, most of its width.
    let own: Vec<&Rule> = rules
        .iter()
        .filter(|rule| {
            (first.y0 - 14.0..bottom + 14.0).contains(&rule.at)
                && rule.from < right
                && rule.to > left
        })
        .collect();
    let wide = own
        .iter()
        .filter(|rule| rule.from < left + 1.0 && rule.to > right - 1.0);
    let outer = wide.min_by(|a, b| (b.to - b.from).total_cmp(&(a.to - a.from)));
    // Whether the texts of a column end alike and do not start alike.
    let ends: Vec<(usize, usize)> = columns
        .iter()
        .map(|column| {
            let parts = lines.iter().flat_map(Line::parts);
            let own = parts.filter(|part| part.0 >= column.0 - 0.5 && part.1 <= column.1 + 0.5);
            own.fold((0, 0), |(starts, ends), part| {
                (
                    starts + usize::from(part.0 - column.0 < 0.8),
                    ends + usize::from(column.1 - part.1 < 0.8),
                )
            })
        })
        .collect();
    let is_right = |column: usize| ends[column].1 > ends[column].0;
    // The edges are where the text of a side starts or ends, or else half
    // way between the columns.
    let mut xs = vec![outer.map_or(left - MARGIN, |rule| rule.from.min(left))];
    xs.extend(columns.windows(2).enumerate().map(|(index, pair)| {
        let (start, end) = (pair[1].0 - MARGIN, pair[0].1 + MARGIN);
        let middle = (pair[0].1 + pair[1].0) / 2.0;
        if is_right(index) && end < pair[1].0 {
            end
        } else if is_right(index + 1) {
            middle
        } else {
            start.max(middle)
        }
    }));
    xs.push(outer.map_or(right + MARGIN, |rule| rule.to.max(right)));
    // A line between two rows, or a place between them.
    let between = |above: f32, below: f32| {
        let mut own = own.iter().map(|rule| rule.at);
        own.find(|at| (above - 2.5..below + 2.5).contains(at))
    };
    // Without lines a row starts where its text does.
    let top = |line: &Line| line.y - line.size * 0.97;
    let start = top(&lines[0]);
    let mut ys = vec![between(first.y0 - 14.0, first.y0).unwrap_or(start)];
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
                    let below = line.area().y0;
                    ys.push(between(above, below).unwrap_or_else(|| top(&line).max(above)));
                }
                rows.push(vec![line]);
            }
        }
    }
    ys.push(between(bottom, bottom + 14.0).unwrap_or(bottom));
    let has_line = |y: f32, x0: f32, x1: f32| {
        let near = |rule: &&Rule| (rule.at - y).abs() < 1.0;
        let covers = |rule: &Rule| rule.from <= x0 + 3.0 && rule.to >= x1 - 3.0;
        own.iter().copied().filter(near).any(covers)
    };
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
                lines: [
                    has_line(ys[row], xs[column], xs[column + 1]),
                    false,
                    has_line(ys[row + 1], xs[column], xs[column + 1]),
                    false,
                ],
            });
            texts.push(self::lines(chunks));
        }
    }
    let mut grid = Grid {
        xs,
        ys,
        cells,
        line: own.first().map(|rule| (rule.width, rule.color)),
    };
    grid::add_fills(&mut grid, fills);
    let mut table = Table {
        grid,
        cells: texts,
        is_ruled: false,
        has_heading: false,
        margin: MARGIN,
        shown: Vec::new(),
    };
    // A text that had one line keeps it where the columns stand close.
    // Other letters are a little wider.
    table.margin = (margin_of(&table) - 0.9).max(0.0);
    table
}
