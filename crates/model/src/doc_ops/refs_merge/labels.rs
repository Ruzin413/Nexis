//! Pages of labels, and envelopes.

use super::*;

/// 1/100 mm as twips.
const fn mm(hundredths: i32) -> Twips {
    ((hundredths as i64 * 1440 + 1270) / 2540) as Twips
}

/// A sheet of labels. Measures in twips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelSize {
    /// What is written on the package.
    pub name: &'static str,
    pub page: (Twips, Twips),
    pub width: Twips,
    pub height: Twips,
    pub across: u16,
    pub down: u16,
    pub top: Twips,
    pub left: Twips,
    /// The space between two labels, across and down.
    pub gap: (Twips, Twips),
}

const A4: (i32, i32) = (21000, 29700);
const LETTER: (i32, i32) = (21590, 27940);

/// All in 1/100 mm.
const fn label(
    name: &'static str,
    page: (i32, i32),
    size: (i32, i32),
    count: (u16, u16),
    from: (i32, i32),
    gap: (i32, i32),
) -> LabelSize {
    LabelSize {
        name,
        page: (mm(page.0), mm(page.1)),
        width: mm(size.0),
        height: mm(size.1),
        across: count.0,
        down: count.1,
        left: mm(from.0),
        top: mm(from.1),
        gap: (mm(gap.0), mm(gap.1)),
    }
}

/// The usual sheets, by the numbers of Avery, which others print too.
pub const LABELS: [LabelSize; 18] = [
    label(
        "L7159, 24 on A4",
        A4,
        (6350, 3390),
        (3, 8),
        (720, 1290),
        (250, 0),
    ),
    label(
        "L7160, 21 on A4",
        A4,
        (6350, 3810),
        (3, 7),
        (720, 1515),
        (250, 0),
    ),
    label(
        "L7161, 18 on A4",
        A4,
        (6350, 4660),
        (3, 6),
        (720, 870),
        (250, 0),
    ),
    label(
        "L7162, 16 on A4",
        A4,
        (9910, 3390),
        (2, 8),
        (465, 1290),
        (250, 0),
    ),
    label(
        "L7163, 14 on A4",
        A4,
        (9910, 3810),
        (2, 7),
        (465, 1515),
        (250, 0),
    ),
    label(
        "L7165, 8 on A4",
        A4,
        (9910, 6770),
        (2, 4),
        (465, 1310),
        (250, 0),
    ),
    label(
        "L7173, 10 on A4",
        A4,
        (9910, 5700),
        (2, 5),
        (465, 600),
        (250, 0),
    ),
    label(
        "L7651, 65 on A4",
        A4,
        (3810, 2120),
        (5, 13),
        (475, 1070),
        (250, 0),
    ),
    label(
        "L7654, 40 on A4",
        A4,
        (4570, 2540),
        (4, 10),
        (970, 2150),
        (260, 0),
    ),
    label(
        "70 x 37 mm, 24 on A4",
        A4,
        (7000, 3700),
        (3, 8),
        (0, 50),
        (0, 0),
    ),
    label(
        "105 x 74 mm, 8 on A4",
        A4,
        (10500, 7400),
        (2, 4),
        (0, 50),
        (0, 0),
    ),
    label(
        "5160, 30 on Letter",
        LETTER,
        (6668, 2540),
        (3, 10),
        (476, 1270),
        (318, 0),
    ),
    label(
        "5161, 20 on Letter",
        LETTER,
        (10160, 2540),
        (2, 10),
        (396, 1270),
        (478, 0),
    ),
    label(
        "5162, 14 on Letter",
        LETTER,
        (10160, 3387),
        (2, 7),
        (396, 2115),
        (478, 0),
    ),
    label(
        "5163, 10 on Letter",
        LETTER,
        (10160, 5080),
        (2, 5),
        (396, 1270),
        (478, 0),
    ),
    label(
        "5164, 6 on Letter",
        LETTER,
        (10160, 8467),
        (2, 3),
        (396, 1270),
        (478, 0),
    ),
    label(
        "5167, 80 on Letter",
        LETTER,
        (4445, 1270),
        (4, 20),
        (711, 1270),
        (787, 0),
    ),
    label(
        "5371, 10 business cards on Letter",
        LETTER,
        (8890, 5080),
        (2, 5),
        (1905, 1270),
        (0, 0),
    ),
];

pub struct EnvelopeSize {
    pub name: &'static str,
    pub width: Twips,
    pub height: Twips,
}

const fn envelope(name: &'static str, width: i32, height: i32) -> EnvelopeSize {
    EnvelopeSize {
        name,
        width: mm(width),
        height: mm(height),
    }
}

pub const ENVELOPES: [EnvelopeSize; 7] = [
    envelope("DL, 220 x 110 mm", 22000, 11000),
    envelope("C6, 162 x 114 mm", 16200, 11400),
    envelope("C5, 229 x 162 mm", 22900, 16200),
    envelope("C4, 324 x 229 mm", 32400, 22900),
    envelope("B5, 250 x 176 mm", 25000, 17600),
    envelope("No. 10, 9.5 x 4.125 in", 24130, 10478),
    envelope("Monarch, 7.5 x 3.875 in", 19050, 9843),
];

/// The space around the text of an envelope.
const EDGE: Twips = 567;
/// Text does not touch the edge of a label.
const INSET: Twips = 113;

impl LabelSize {
    /// Whether all fits on the sheet.
    pub fn is_valid(&self) -> bool {
        let n = |v: u16| Twips::from(v);
        let across = n(self.across) * self.width + (n(self.across) - 1) * self.gap.0;
        let down = n(self.down) * self.height + (n(self.down) - 1) * self.gap.1;
        (1..=20).contains(&self.across)
            && (1..=60).contains(&self.down)
            && self.width >= 200
            && self.height >= 200
            && [self.top, self.left, self.gap.0, self.gap.1]
                .iter()
                .all(|v| (0..=31680).contains(v))
            && self.left + across <= self.page.0 + 20
            && self.top + down <= self.page.1 + 20
    }
}

/// A paragraph that takes no room, behind a table that fills the page.
fn smallest() -> Paragraph {
    let small = CharFormat {
        size: Some(2),
        size_cs: Some(2),
        ..CharFormat::default()
    };
    let format = ParaFormat {
        space_before: Some(0),
        space_after: Some(0),
        line_spacing: Some(LineSpacing::Exact(20)),
        mark: Some(Arc::new(small)),
        ..ParaFormat::default()
    };
    Paragraph {
        text: RichText::default(),
        format,
    }
}

/// Cells of a table without lines, whose rows have an exact height.
struct Frame<'a> {
    /// The prefix of markup, with its colon.
    prefix: &'a str,
    blocks: Vec<(BlockId, Block)>,
}

impl Frame<'_> {
    fn cell(&mut self, doc: &mut Doc, width: Twips, middle: bool, inside: Vec<Paragraph>) -> Cell {
        let p = self.prefix;
        let place = if middle { "center" } else { "top" };
        let mut cell = Cell::new(doc.new_cell_id());
        cell.width = Some(width);
        cell.origin = Some(Arc::from(format!(
            "<{p}tc><{p}tcPr><{p}tcW {p}w=\"{width}\" {p}type=\"dxa\"/>\
             <{p}vAlign {p}val=\"{place}\"/></{p}tcPr></{p}tc>"
        )));
        for one in inside {
            let id = doc.new_block_id();
            self.blocks.push((id, Block::Paragraph(one)));
            cell.blocks.push(id);
        }
        cell
    }

    fn row(&self, height: Twips, cells: Vec<Cell>) -> Row {
        let p = self.prefix;
        Row {
            cells,
            origin: Some(Arc::from(format!(
                "<{p}tr><{p}trPr><{p}cantSplit/><{p}trHeight {p}val=\"{height}\" \
                 {p}hRule=\"exact\"/></{p}trPr></{p}tr>"
            ))),
        }
    }

    fn table(&self, grid: Vec<Twips>, rows: Vec<Row>) -> Block {
        let p = self.prefix;
        let columns: String = grid
            .iter()
            .map(|w| format!("<{p}gridCol {p}w=\"{w}\"/>"))
            .collect();
        let origin = format!(
            "<{p}tbl><{p}tblPr><{p}tblW {p}w=\"0\" {p}type=\"auto\"/>\
             <{p}tblLayout {p}type=\"fixed\"/><{p}tblCellMar>\
             <{p}left {p}w=\"0\" {p}type=\"dxa\"/><{p}right {p}w=\"0\" {p}type=\"dxa\"/>\
             </{p}tblCellMar><{p}tblLook {p}val=\"0000\"/></{p}tblPr>\
             <{p}tblGrid>{columns}</{p}tblGrid></{p}tbl>"
        );
        Block::Table(Table {
            grid,
            rows,
            origin: Some(Arc::from(origin)),
        })
    }
}

/// An address in a label or on an envelope: lines close together.
fn lines(text: RichText, indent: Twips, align: Option<Align>) -> Paragraph {
    let format = ParaFormat {
        space_before: Some(0),
        space_after: Some(0),
        line_spacing: Some(LineSpacing::Auto(240)),
        indent_left: Some(indent),
        indent_right: Some(INSET),
        align,
        ..ParaFormat::default()
    };
    Paragraph { text, format }
}

impl Doc {
    /// Puts `new` in place of all there is, on pages of their own size.
    fn instead(&self, page: PageSetup, new: Fragment) -> Vec<DocOp> {
        let mut ops = Vec::new();
        for place in self.headers() {
            ops.extend(self.remove_header(place));
        }
        let last = new.top.last().copied();
        ops.push(DocOp::InsertBlocks {
            parent: Container::Body,
            after: None,
            blocks: new,
        });
        if let (Some(first), Some(_)) = (self.body().first(), last) {
            ops.push(DocOp::DeleteBlocks {
                first: *first,
                count: self.body().len(),
            });
        }
        ops.push(DocOp::SetPage(page));
        ops
    }

    /// Makes the document a sheet of empty labels, with `first` in the
    /// first one. `prefix` is that of the markup, such as `w:`.
    pub fn label_page(&mut self, size: &LabelSize, first: RichText, prefix: &str) -> Vec<DocOp> {
        if !size.is_valid() {
            return Vec::new();
        }
        let mut frame = Frame {
            prefix,
            blocks: Vec::new(),
        };
        let gaps = size.gap.0 > 0;
        let mut grid = Vec::new();
        for i in 0..size.across {
            if gaps && i > 0 {
                grid.push(size.gap.0);
            }
            grid.push(size.width);
        }
        let mut first = Some(first);
        let mut rows = Vec::new();
        for r in 0..size.down {
            if r > 0 && size.gap.1 > 0 {
                let cells = grid.iter().map(|w| {
                    let blank = lines(RichText::default(), 0, None);
                    frame.cell(self, *w, false, vec![blank])
                });
                let cells = cells.collect();
                rows.push(frame.row(size.gap.1, cells));
            }
            let mut cells = Vec::new();
            for (i, w) in grid.iter().enumerate() {
                let text = match gaps && i % 2 == 1 {
                    true => RichText::default(),
                    false => first.take().unwrap_or_default(),
                };
                let one = lines(text, INSET, None);
                cells.push(frame.cell(self, *w, true, vec![one]));
            }
            rows.push(frame.row(size.height, cells));
        }
        let table = frame.table(grid, rows);
        let (id, end) = (self.new_block_id(), self.new_block_id());
        let mut blocks = frame.blocks;
        blocks.push((id, table));
        blocks.push((end, Block::Paragraph(smallest())));
        let n = |v: u16| Twips::from(v);
        let down = n(size.down) * size.height + (n(size.down) - 1) * size.gap.1;
        let page = PageSetup {
            width: size.page.0,
            height: size.page.1,
            landscape: size.page.0 > size.page.1,
            top: size.top,
            left: size.left,
            right: 0,
            bottom: (size.page.1 - size.top - down - 60).max(0),
            header: 0,
            footer: 0,
            ..PageSetup::a4()
        };
        let top = vec![id, end];
        self.instead(page, Fragment { top, blocks })
    }

    /// The table of a sheet of labels, and the cells that are labels.
    fn label_cells(&self) -> Option<(BlockId, Vec<CellId>)> {
        let id = self.body().iter().find(|b| self.table(**b).is_some())?;
        let table = self.table(*id)?;
        let all = table.rows.iter().flat_map(|r| &r.cells);
        let width = |c: &Cell| c.width.unwrap_or(0);
        let first = width(table.rows.first()?.cells.first()?);
        // The space between labels has cells too, which are narrow, and
        // rows, which are low.
        let tallest = table.rows.iter().filter_map(row_height).max();
        let low = |r: &Row| match (row_height(r), tallest) {
            (Some(h), Some(t)) => h * 2 < t,
            _ => false,
        };
        let labels = match table.rows.iter().any(low) {
            false => all
                .filter(|c| width(c) * 2 >= first)
                .map(|c| c.id)
                .collect(),
            true => {
                let rows = table.rows.iter().filter(|r| !low(r)).flat_map(|r| &r.cells);
                rows.filter(|c| width(c) * 2 >= first)
                    .map(|c| c.id)
                    .collect()
            }
        };
        Some((*id, labels))
    }

    /// How many labels the first table of the document has.
    pub fn label_count(&self) -> usize {
        self.label_cells().map_or(0, |c| c.1.len())
    }

    /// Writes what is in the first label into all others; with `next` each
    /// is for the next person.
    pub fn copy_first_label(&mut self, next: bool) -> Vec<DocOp> {
        let Some((_, cells)) = self.label_cells() else {
            return Vec::new();
        };
        let Some(first) = cells.first().and_then(|c| self.cell(*c)) else {
            return Vec::new();
        };
        let ids = first.blocks.clone();
        let mut ops = Vec::new();
        for cell in &cells[1..] {
            let old = self
                .cell(*cell)
                .map(|c| c.blocks.clone())
                .unwrap_or_default();
            let mut blocks = Vec::new();
            let top = self.copies(&ids, &mut blocks);
            // The next person comes before the first word.
            let begins = blocks.iter_mut().find_map(|(_, b)| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            });
            let Some(p) = begins else { continue };
            let look = p.text.format_at(0).cloned().unwrap_or_default();
            if next {
                let mut text = RichText::default();
                text.push_object(Inline::field_start("NEXT"), look.clone());
                text.push_str(&unresolved("NEXT").unwrap_or_default(), look.clone());
                text.push_object(Inline::field_end(), look);
                text.append(std::mem::take(&mut p.text));
                p.text = text;
            }
            ops.push(DocOp::InsertBlocks {
                parent: Container::Cell(*cell),
                after: None,
                blocks: Fragment { top, blocks },
            });
            if let Some(b) = old.first() {
                ops.push(DocOp::DeleteBlocks {
                    first: *b,
                    count: old.len(),
                });
            }
        }
        ops
    }

    /// Puts an envelope in front of the document, or in place of it: who
    /// sends it is at the top left, whom it is for in the middle.
    pub fn envelope(
        &mut self,
        size: (Twips, Twips),
        sender: &str,
        to: RichText,
        instead: bool,
        prefix: &str,
    ) -> Vec<DocOp> {
        let (width, height) = (size.0.max(size.1), size.0.min(size.1));
        let mut frame = Frame {
            prefix,
            blocks: Vec::new(),
        };
        let small = CharFormat {
            size: Some(20),
            size_cs: Some(20),
            ..CharFormat::default()
        };
        let room = width - 2 * EDGE;
        let upper = (height * 45 / 100 - EDGE).max(400);
        let lower = (height - 2 * EDGE - upper - 60).max(400);
        let from = lines(RichText::plain(&clean_text(sender), small), 0, None);
        let to = lines(to, width * 42 / 100 - EDGE, None);
        let cells = [(upper, from), (lower, to)].map(|(h, p)| {
            let cell = frame.cell(self, room, false, vec![p]);
            frame.row(h, vec![cell])
        });
        let table = frame.table(vec![room], cells.into());
        let (id, end) = (self.new_block_id(), self.new_block_id());
        let mut blocks = frame.blocks;
        blocks.push((id, table));
        blocks.push((end, Block::Paragraph(smallest())));
        let page = PageSetup {
            width,
            height,
            landscape: true,
            top: EDGE,
            bottom: EDGE,
            left: EDGE,
            right: EDGE,
            header: 0,
            footer: 0,
            ..PageSetup::a4()
        };
        let new = Fragment {
            top: vec![id, end],
            blocks,
        };
        if instead {
            return self.instead(page, new);
        }
        let mut ops = vec![
            DocOp::InsertBlocks {
                parent: Container::Body,
                after: None,
                blocks: new,
            },
            DocOp::FormatParagraph {
                block: end,
                props: vec![ParaProp::Section(Some(Arc::new(SectionBreak {
                    page,
                    origin: None,
                })))],
            },
        ];
        // The letter itself still begins with page 1.
        if self.sections().len() == 1 && self.page.first_number.is_none() {
            ops.push(DocOp::SetPage(PageSetup {
                first_number: Some(1),
                ..self.page
            }));
        }
        ops
    }
}

/// The height a row asks for.
fn row_height(row: &Row) -> Option<Twips> {
    let origin = row.origin.as_deref()?;
    let at = origin.find("trHeight")?;
    let tag = origin[at..].split('>').next()?;
    let value = tag.split("val=\"").nth(1)?;
    value.split('"').next()?.parse().ok()
}
