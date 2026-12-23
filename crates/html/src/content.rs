//! What was copied, between HTML and the documents: paragraphs, lists,
//! tables and pictures, in the words of the model.

use std::collections::BTreeMap;

use ed_model::doc::{Align, Level, Media, Paragraph, Twips};

/// Deeper tables than this are read as text.
pub const MAX_DEPTH: usize = 8;
/// Of tables, together with merged ones.
pub const MAX_CELLS: usize = 2_000_000;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Content {
    pub blocks: Vec<Block>,
    /// The levels of the lists that [`ListItem::list`] counts.
    pub lists: Vec<Vec<Level>>,
    /// The pictures, by the names that the [`ed_model::doc::Image`]s in the
    /// text have.
    pub media: BTreeMap<String, Media>,
    /// The last paragraph is only a part of one: what comes after the place
    /// it is pasted at goes on in its line.
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Para),
    Table(Table),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Para {
    /// A style every document can have, by its name in English and in lower
    /// case: `heading 1`, `title`, `quote`.
    pub style: Option<String>,
    pub list: Option<ListItem>,
    /// Its format has neither a style nor a list.
    pub text: Paragraph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListItem {
    /// In [`Content::lists`].
    pub list: usize,
    pub level: u8,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    /// The width of each column, where it is known.
    pub columns: Vec<Option<Twips>>,
    pub rows: Vec<Row>,
    /// Where it stands between the margins.
    pub align: Option<Align>,
    pub indent: Twips,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    pub height: Option<Twips>,
    /// Repeated on each page.
    pub header: bool,
    /// From left to right. Columns that a cell above covers have none.
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Upright {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cell {
    /// The column it starts in.
    pub column: usize,
    /// How many columns and rows it covers, at least 1.
    pub columns: usize,
    pub rows: usize,
    pub width: Option<Twips>,
    pub blocks: Vec<Block>,
    pub fill: Option<u32>,
    /// Left, right, top, bottom.
    pub lines: [Option<Line>; 4],
    pub upright: Option<Upright>,
    /// Between the lines and the text: left, right, top, bottom.
    pub padding: [Option<Twips>; 4],
    pub no_wrap: bool,
    /// A number format of a sheet, such as `#,##0.00`.
    pub number_format: Option<String>,
    /// What a sheet has in the cell, where that is said and not only shown.
    pub value: Option<Value>,
    /// Without the `=`.
    pub formula: Option<String>,
    /// Text goes to this side where its paragraphs say nothing.
    pub align: Option<Align>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Text,
    Bool(bool),
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    /// Eighths of a point.
    pub width: u32,
    /// `None` is automatic.
    pub color: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Solid,
    Double,
    Dotted,
    Dashed,
    DotDash,
    DotDotDash,
    /// Thinner than any other.
    Hair,
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The one table that this is, with nothing but empty lines around it.
    pub fn only_table(&self) -> Option<&Table> {
        let full = self.blocks.iter().filter(|b| match b {
            Block::Para(p) => !p.text.text.is_empty(),
            Block::Table(_) => true,
        });
        let mut full = full;
        match (full.next(), full.next()) {
            (Some(Block::Table(t)), None) => Some(t),
            _ => None,
        }
    }

    /// The words, a line for each paragraph and row, as other programs get
    /// them.
    pub fn plain(&self) -> String {
        let mut out = String::new();
        write_plain(&self.blocks, "\n", &mut out);
        if out.ends_with('\n') {
            out.pop();
        }
        out
    }
}

fn write_plain(blocks: &[Block], end: &str, out: &mut String) {
    for b in blocks {
        match b {
            Block::Para(p) => {
                let shown = |c: &char| *c != ed_model::doc::OBJECT;
                out.extend(p.text.text.text.chars().filter(shown));
                out.push_str(end);
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for (i, cell) in row.cells.iter().enumerate() {
                        if i > 0 {
                            out.push('\t');
                        }
                        let mut text = String::new();
                        write_plain(&cell.blocks, " ", &mut text);
                        out.push_str(text.trim_end());
                    }
                    out.push('\n');
                }
            }
        }
    }
}
