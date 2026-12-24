//! What stands around plain paragraphs: lists, tables, headers and footers,
//! comments and notes, the look of styles, and changes to the whole text.

use ed_model::doc::{
    AbstractNum, Align, Block, BlockId, COLOR_SETS, Cell, CellId, CharFormat, CharProp, Color,
    CommentInfo, Container, Doc, FONT_SETS, FontRef, Fragment, HeaderKind, HeaderPages,
    HeaderPlace, LineSpacing, ListPreset, NoteKind, Num, NumFormat, PageField, ParaFormat,
    ParaProp, Paragraph, Pos, RichText, Row, Table, Twips,
};
use ed_model::doc_ops::{DocOp, RowContent};
use ed_model::history::Document;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::design::{TableTask, WordTask};
use super::{
    AlignArg, MAX_CHANGES, MAX_MATCHES, WordTools, changes, check_count, no_block, text_ops,
};
use crate::cell_format::parse_color;
use crate::rewrite::{apply_edits, checked_text, fresh_ids, occurrences, replace_found, short};
use crate::tools::object;

/// Most cells one call puts into tables.
pub const MAX_TABLE_CELLS: usize = 2_000;
const MAX_COLUMNS: usize = 20;
/// Most places `replace_everywhere` changes.
const MAX_REPLACED: usize = 5_000;
const LEAST_COLUMN: Twips = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ListArg {
    Bullet,
    Number,
    NepaliNumber,
    None,
}

impl ListArg {
    pub const NAMES: [&'static str; 4] = ["bullet", "number", "nepali_number", "none"];

    pub fn preset(self) -> Option<ListPreset> {
        match self {
            ListArg::Bullet => Some(ListPreset::Bullets),
            ListArg::Number => Some(ListPreset::Numbers),
            ListArg::NepaliNumber => Some(ListPreset::Devanagari),
            ListArg::None => None,
        }
    }
}

/// The lists one proposal makes.
pub(super) struct Lists {
    next_abstract: u32,
    next_num: u32,
    pub ops: Vec<DocOp>,
}

impl Lists {
    pub fn new(doc: &Doc) -> Self {
        let last = doc.numbering.abstracts.keys().next_back();
        let num = doc.numbering.nums.keys().next_back();
        Self {
            next_abstract: last.map_or(0, |m| m.saturating_add(1)),
            // 0 stands for no list.
            next_num: num.map_or(1, |m| m.saturating_add(1)),
            ops: Vec::new(),
        }
    }

    /// The number of a new list.
    pub fn add(&mut self, preset: ListPreset) -> u32 {
        let (id, num) = (self.next_abstract, self.next_num);
        self.next_abstract = id.saturating_add(1);
        self.next_num = num.saturating_add(1);
        let levels = AbstractNum {
            levels: preset.levels(),
            ..AbstractNum::default()
        };
        let list = Num {
            abstract_id: id,
            ..Num::default()
        };
        self.ops.push(DocOp::SetAbstractNum {
            id,
            def: Some(levels),
        });
        self.ops.push(DocOp::SetNum {
            id: num,
            def: Some(list),
        });
        num
    }
}

/// The list that paragraph is in, if it is of this kind.
pub(super) fn list_like(doc: &Doc, id: BlockId, kind: ListArg) -> Option<u32> {
    let (num, level) = doc.list_of(id)?;
    let format = &doc.list_level(num, level)?.format;
    let same = match kind {
        ListArg::Bullet => *format == NumFormat::Bullet,
        ListArg::Number => *format == NumFormat::Decimal,
        ListArg::NepaliNumber => *format == NumFormat::Devanagari,
        ListArg::None => false,
    };
    same.then_some(num)
}

/// Puts a paragraph into the list `num`, or out of any for `None`.
pub(super) fn list_props(
    doc: &Doc,
    format: &ParaFormat,
    num: Option<u32>,
    level: u8,
) -> Vec<ParaProp> {
    match num {
        Some(num) => vec![
            ParaProp::List(Some(num)),
            ParaProp::ListLevel(Some(level)),
            // The list's own indents count.
            ParaProp::IndentLeft(None),
            ParaProp::IndentFirst(None),
        ],
        None => {
            let own = ParaFormat {
                list: None,
                list_level: None,
                ..format.clone()
            };
            let from_style = doc.resolve_para(&own).list.is_some_and(|n| n != 0);
            vec![
                ParaProp::List(from_style.then_some(0)),
                ParaProp::ListLevel(None),
            ]
        }
    }
}

/// Points as twentieths, within what Word takes.
pub(super) fn twips(name: &str, points: f64) -> Result<Twips, String> {
    if !(0.0..=1584.0).contains(&points) {
        return Err(format!("{name} is in points, from 0 to 1584."));
    }
    Ok((points * 20.0).round() as Twips)
}

pub(super) fn line_spacing(lines: f64) -> Result<LineSpacing, String> {
    if !(0.5..=10.0).contains(&lines) {
        return Err("line_spacing is in lines, from 0.5 to 10, such as 1.15.".into());
    }
    Ok(LineSpacing::Auto((lines * 240.0).round() as u32))
}

/// Ids for the blocks and cells of one proposal.
struct Ids(u64);

impl Ids {
    fn new(doc: &mut Doc) -> Self {
        Ids(fresh_ids(doc.new_block_id().0))
    }

    fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }
}

/// The look a new cell takes: that of the cell beside it.
#[derive(Clone, Default)]
struct CellLook {
    cell: Option<Cell>,
    para: ParaFormat,
    chars: CharFormat,
}

impl CellLook {
    fn of(doc: &Doc, cell: &Cell) -> Self {
        let first = cell.blocks.iter().find_map(|b| doc.paragraph(*b));
        let (para, chars) = first.map_or_else(Default::default, |p| {
            let chars = p.text.spans.first().map(|s| s.format.clone());
            let mark = p.format.mark.as_deref().cloned();
            let chars = chars.or(mark).unwrap_or_default();
            (p.format.clone(), chars)
        });
        Self {
            cell: Some(Cell {
                tracked: None,
                ..cell.clone()
            }),
            para: ParaFormat {
                mark: None,
                change: None,
                comment: None,
                origin: None,
                ..para
            },
            chars: CharFormat {
                link: None,
                ..chars.untracked()
            },
        }
    }

    /// A cell with a paragraph for each line of `text`.
    fn make(&self, ids: &mut Ids, text: &str, blocks: &mut Vec<(BlockId, Block)>) -> Cell {
        let id = CellId(ids.next());
        let mut cell = match &self.cell {
            Some(c) => Cell { id, ..c.clone() },
            None => Cell::new(id),
        };
        cell.blocks.clear();
        for line in text.split('\n') {
            let id = BlockId(ids.next());
            let paragraph = Paragraph {
                text: RichText::plain(line, self.chars.clone()),
                format: self.para.clone(),
            };
            cell.blocks.push(id);
            blocks.push((id, Block::Paragraph(paragraph)));
        }
        cell
    }
}

/// Text for a cell; numbers and the like as they are written.
fn cell_text(value: &Value) -> Result<String, String> {
    let text = match value {
        Value::Null => String::new(),
        Value::String(t) => checked_text(t)?,
        Value::Number(_) | Value::Bool(_) => value.to_string(),
        _ => return Err("A cell holds text or a number, not a list or object.".into()),
    };
    if text.contains(ed_model::doc::OBJECT) {
        return Err("New text cannot hold the object character U+FFFC.".into());
    }
    Ok(text)
}

/// Words before and after a number: a currency or a unit.
fn unit(text: &str) -> Option<(&str, &str)> {
    let first = text.find(char::is_numeric)?;
    let last = text.rfind(char::is_numeric)?;
    let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
    let inside = &text[first..end];
    let number = |c: char| c.is_numeric() || " .,".contains(c);
    let (before, after) = (text[..first].trim(), text[end..].trim());
    let short = before.chars().count() <= 3 && after.split_whitespace().count() <= 2;
    (short && inside.chars().all(number)).then_some((before, after))
}

/// Numbers, or numbers that all have the same unit.
fn all_numbers<'a>(cells: impl Iterator<Item = &'a String> + Clone) -> bool {
    let mut units = cells.clone().map(|t| unit(t.trim()));
    let first = units.next().flatten();
    cells.clone().all(|t| is_number(t)) || first.is_some() && units.all(|u| u == first)
}

/// How the text of a document sets thousands apart, if it does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Thousands {
    /// 1,250,000
    Threes,
    /// 12,50,000, as in South Asia.
    Lakhs,
}

fn thousands(doc: &ed_model::doc::Doc) -> Option<Thousands> {
    let mut found = None;
    let texts = doc.body().iter().filter_map(|b| doc.paragraph(*b));
    for text in texts.take(3_000).map(|p| &p.text.text) {
        let digits = |c: char| c.is_numeric() || c == ',';
        for run in text.split(|c| !digits(c)) {
            let groups: Vec<usize> = run
                .trim_matches(',')
                .split(',')
                .map(|g| g.chars().count())
                .collect();
            let [_, middle @ .., last] = &groups[..] else {
                continue;
            };
            if *last != 3 {
                continue;
            }
            if !middle.is_empty() && middle.iter().all(|g| *g == 2) {
                return Some(Thousands::Lakhs);
            }
            if middle.iter().all(|g| *g == 3) {
                found = Some(Thousands::Threes);
            }
        }
    }
    found
}

/// A number, with its unit if it has one, with thousands set apart.
fn set_apart(text: &str, how: Thousands) -> String {
    let Some(first) = text.find(char::is_numeric) else {
        return text.to_owned();
    };
    let rest = &text[first..];
    let end = rest.find(|c: char| !c.is_numeric()).unwrap_or(rest.len());
    let digits: Vec<char> = rest[..end].chars().collect();
    // Set apart already, or too short.
    if digits.len() < 4 || rest[end..].starts_with(',') {
        return text.to_owned();
    }
    let mut out = String::from(&text[..first]);
    for (i, d) in digits.iter().enumerate() {
        let left = digits.len() - i;
        let gap = match how {
            Thousands::Threes => left % 3 == 0,
            Thousands::Lakhs => left == 3 || left > 3 && left % 2 == 1,
        };
        if i > 0 && gap {
            out.push(',');
        }
        out.push(*d);
    }
    out + &rest[end..]
}

/// Numbers that may be years are not touched.
fn may_be_year(text: &str) -> bool {
    let text = text.trim();
    let n = text.chars().filter_map(|c| match c {
        '०'..='९' => Some(c as u32 - '०' as u32),
        _ => c.to_digit(10),
    });
    text.chars().count() == 4
        && text.chars().all(char::is_numeric)
        && (1900..2200).contains(&n.fold(0, |a, d| a * 10 + d))
}

/// Least room between a table and the text beside it.
pub(super) const AIR: i32 = 160;

fn is_number(text: &str) -> bool {
    let digits = text.chars().filter(|c| c.is_numeric()).count();
    let other = |c: char| !c.is_numeric() && !" .,-+%()$€£रु₹Rs/".contains(c);
    digits > 0 && !text.contains(other)
}

impl WordTools<'_> {
    /// Room before or after a paragraph beside a table, if it has less.
    fn air(&self, id: BlockId, before: bool) -> Option<DocOp> {
        let p = self.scratch.paragraph(id).filter(|p| !p.text.is_empty())?;
        let now = self.scratch.para_format(id)?;
        let now = if before {
            now.space_before
        } else {
            now.space_after
        };
        if now.unwrap_or(0) >= AIR {
            return None;
        }
        let mut format = p.format.clone();
        match before {
            true => format.space_before = Some(AIR),
            false => format.space_after = Some(AIR),
        }
        Some(DocOp::SetParaFormat { block: id, format })
    }

    /// In a document whose looks are asked for, a new table comes with one:
    /// in the colors of the theme, unless the user has tables that look
    /// another way.
    fn table_look(&mut self, ops: &[DocOp], table: BlockId, header: bool) -> Vec<DocOp> {
        let theirs = |id: &BlockId| {
            let there = matches!(self.scratch.block(*id), Some(Block::Table(_)));
            there && !self.touched.contains(id)
        };
        if !self.design || !header || self.scratch.body().iter().any(theirs) {
            return Vec::new();
        }
        let Some(hands) = &mut self.hands else {
            return Vec::new();
        };
        let mut doc = self.scratch.clone();
        if ops.iter().any(|op| doc.apply(op).is_err()) {
            return Vec::new();
        }
        let task = WordTask::Table(TableTask {
            table: table.0,
            design: Some("theme".into()),
            total_row: None,
            first_column: None,
        });
        // Without it the table is plain, which is no fault.
        hands.work(&doc, &task).map(|w| w.ops).unwrap_or_default()
    }

    pub(super) fn insert_table(&mut self, args: InsertTableArgs) -> Result<Value, String> {
        let columns = args.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Err("rows holds no cells. Give a list of rows, each a list of texts.".into());
        }
        if columns > MAX_COLUMNS || columns * args.rows.len() > MAX_TABLE_CELLS {
            return Err(format!(
                "A table takes at most {MAX_COLUMNS} columns and {MAX_TABLE_CELLS} cells."
            ));
        }
        let mut texts = Vec::new();
        for row in &args.rows {
            let row = row.iter().map(cell_text).collect::<Result<Vec<_>, _>>()?;
            let blank = std::iter::repeat_n(String::new(), columns - row.len());
            texts.push(row.into_iter().chain(blank).collect::<Vec<String>>());
        }
        let (parent, after, neighbour) = self.place(args.after, args.before)?;
        if matches!(parent, Container::Cell(_)) {
            return Err("A table cannot go into the cell of another table.".into());
        }
        let header = args.header.unwrap_or(texts.len() > 1);
        let width = self.scratch.page.text_width().max(LEAST_COLUMN);
        let grid = column_widths(&texts, width);
        let numbers: Vec<bool> = (0..columns)
            .map(|c| {
                let body = texts.iter().skip(usize::from(header)).map(|r| &r[c]);
                let filled = body.filter(|t| !t.trim().is_empty());
                filled.clone().next().is_some() && all_numbers(filled)
            })
            .collect();

        // As the text of the document writes them.
        if let Some(how) = thousands(&self.scratch) {
            let body = usize::from(header);
            for c in (0..columns).filter(|c| numbers[*c]) {
                if !texts[body..]
                    .iter()
                    .all(|r| may_be_year(&r[c]) || r[c].is_empty())
                {
                    texts[body..]
                        .iter_mut()
                        .for_each(|r| r[c] = set_apart(&r[c], how));
                }
            }
        }
        let mut ids = Ids::new(&mut self.scratch);
        let mut blocks = Vec::new();
        let mut rows = Vec::new();
        for (r, texts) in texts.iter().enumerate() {
            let bold = (header && r == 0).then_some(true);
            let cells = texts.iter().enumerate().map(|(c, text)| {
                let look = CellLook {
                    cell: None,
                    para: ParaFormat {
                        align: numbers[c].then_some(Align::Right),
                        space_after: Some(0),
                        ..ParaFormat::default()
                    },
                    chars: CharFormat {
                        bold,
                        bold_cs: bold,
                        ..CharFormat::default()
                    },
                };
                Cell {
                    width: Some(grid[c]),
                    ..look.make(&mut ids, text, &mut blocks)
                }
            });
            rows.push(Row {
                cells: cells.collect(),
                origin: None,
            });
        }
        let id = BlockId(ids.next());
        let table = Table {
            grid,
            rows,
            origin: None,
        };
        let (row_count, cells) = (table.rows.len(), cells_json(&table));
        blocks.push((id, Block::Table(table)));
        // Two tables with nothing between them become one in Word, and
        // something must follow a table.
        let siblings = self.scratch.children(parent).unwrap_or_default();
        let at = after.and_then(|a| siblings.iter().position(|b| *b == a));
        let next = siblings.get(at.map_or(0, |i| i + 1));
        let is_table = |b: Option<&BlockId>| b.is_some_and(|b| self.scratch.table(*b).is_some());
        let air = [
            after.and_then(|a| self.air(a, false)),
            next.and_then(|n| self.air(*n, true)),
        ];
        let mut top = vec![id];
        let blank = |blocks: &mut Vec<_>, id: u64| {
            let id = BlockId(id);
            blocks.push((id, Block::Paragraph(Paragraph::default())));
            id
        };
        if is_table(after.as_ref()) {
            top.insert(0, blank(&mut blocks, ids.next()));
        }
        if next.is_none() || is_table(next) {
            top.push(blank(&mut blocks, ids.next()));
        }
        let mut ops = vec![DocOp::InsertBlocks {
            parent,
            after,
            blocks: Fragment { top, blocks },
        }];
        ops.extend(air.into_iter().flatten());
        ops.extend(self.blank_document(parent));
        let look = self.table_look(&ops, id, header);
        ops.extend(look);
        let near = neighbour.and_then(|id| self.scratch.paragraph(id));
        let near = near.map(|p| short(&p.text.text, 30)).unwrap_or_default();
        let place = match near.is_empty() {
            true => String::new(),
            false if args.before.is_some() => format!(" before \u{201c}{near}\u{201d}"),
            false => format!(" after \u{201c}{near}\u{201d}"),
        };
        let label = format!("Insert a table of {row_count} rows and {columns} columns{place}");
        let details = json!({"table": id.0, "cells": cells});
        self.propose(label, ops, vec![id], details)
    }

    pub(super) fn change_table(&mut self, args: ChangeTableArgs) -> Result<Value, String> {
        let id = BlockId(args.table);
        let Some(table) = self.scratch.table(id) else {
            return Err(match self.scratch.block(id) {
                Some(_) => format!("Block {} is not a table. Give the id of the table.", id.0),
                None => no_block(id),
            });
        };
        let table = table.clone();
        let (rows, columns) = (table.rows.len(), table.grid.len());
        let row_changes = args.insert_rows.is_some() || !args.delete_rows.is_empty();
        let column_changes = args.insert_columns.is_some() || !args.delete_columns.is_empty();
        if row_changes && column_changes {
            return Err("Change rows and columns in two calls, rows first.".into());
        }
        if !row_changes && !column_changes {
            return Err("Give insert_rows, delete_rows, insert_columns or delete_columns. To change the text of a cell, use replace_text with the id of its paragraph.".into());
        }
        let mut ids = Ids::new(&mut self.scratch);
        let mut ops = Vec::new();
        let mut what = Vec::new();
        let mut new_cells = Vec::new();
        if let Some(new) = &args.insert_rows {
            let at = position("insert_rows", new.at, rows)?;
            check_count(new.rows.len(), MAX_TABLE_CELLS / columns.max(1))?;
            // New rows look like the one above them, but not like a header.
            let like = if at > 1 { at - 1 } else { at.min(rows - 1) };
            let like = &table.rows[like].cells;
            if like.iter().any(|c| c.v_merge.is_some()) {
                return Err("The row beside the new ones has cells merged over several rows, so rows cannot be added there.".into());
            }
            let looks: Vec<CellLook> = like
                .iter()
                .map(|c| CellLook::of(&self.scratch, c))
                .collect();
            for (i, texts) in new.rows.iter().enumerate() {
                if texts.len() > looks.len() {
                    return Err(format!(
                        "A new row has {} cells, but the rows there have {}.",
                        texts.len(),
                        looks.len()
                    ));
                }
                let mut blocks = Vec::new();
                let mut row = Row::default();
                for (c, look) in looks.iter().enumerate() {
                    let text = texts.get(c).map_or(Ok(String::new()), cell_text)?;
                    row.cells.push(look.make(&mut ids, &text, &mut blocks));
                }
                new_cells.push(row_json(&row));
                ops.push(DocOp::InsertRow {
                    table: id,
                    index: at + i,
                    row: RowContent { row, blocks },
                });
            }
            what.push(counted("add", new.rows.len(), "row"));
        }
        if !args.delete_rows.is_empty() {
            let mut gone = positions("delete_rows", &args.delete_rows, rows)?;
            if gone.len() == rows {
                return Err("This would delete every row. To delete the table, use delete_blocks with its id.".into());
            }
            if gone
                .iter()
                .any(|r| table.rows[*r].cells.iter().any(|c| c.v_merge.is_some()))
            {
                return Err("One of these rows has cells merged over several rows and cannot be deleted here.".into());
            }
            let new = args.insert_rows.as_ref();
            let added = new.map_or((rows, 0), |n| (n.at - 1, n.rows.len()));
            gone.reverse();
            ops.extend(gone.iter().map(|r| DocOp::DeleteRow {
                table: id,
                index: if *r >= added.0 { r + added.1 } else { *r },
            }));
            what.push(counted("delete", gone.len(), "row"));
        }
        if column_changes && !table.is_simple() {
            return Err(
                "This table has merged cells, so its columns cannot be changed here.".into(),
            );
        }
        let total: Twips = table.grid.iter().sum();
        let mut grid = table.grid.clone();
        if let Some(new) = &args.insert_columns {
            let at = position("insert_columns", new.at, columns)?;
            check_count(new.columns.len(), MAX_COLUMNS)?;
            if columns + new.columns.len() > MAX_COLUMNS * 3 {
                return Err("The table would have too many columns.".into());
            }
            let like = at.saturating_sub(1);
            let looks: Vec<CellLook> = table
                .rows
                .iter()
                .map(|r| CellLook::of(&self.scratch, &r.cells[like]))
                .collect();
            let width = (total / columns as Twips).max(LEAST_COLUMN);
            for (i, texts) in new.columns.iter().enumerate() {
                if texts.len() > rows {
                    return Err(format!(
                        "A new column has {} cells, but the table has {rows} rows.",
                        texts.len()
                    ));
                }
                let mut blocks = Vec::new();
                let mut cells = Vec::new();
                for (r, look) in looks.iter().enumerate() {
                    let text = texts.get(r).map_or(Ok(String::new()), cell_text)?;
                    cells.push(look.make(&mut ids, &text, &mut blocks));
                }
                let row = Row {
                    cells,
                    origin: None,
                };
                new_cells.push(row_json(&row));
                grid.insert(at + i, width);
                ops.push(DocOp::InsertColumn {
                    table: id,
                    index: at + i,
                    width,
                    cells: row.cells,
                    blocks,
                });
            }
            what.push(counted("add", new.columns.len(), "column"));
        }
        if !args.delete_columns.is_empty() {
            let mut gone = positions("delete_columns", &args.delete_columns, columns)?;
            if gone.len() == columns {
                return Err("This would delete every column. To delete the table, use delete_blocks with its id.".into());
            }
            let new = args.insert_columns.as_ref();
            let added = new.map_or((columns, 0), |n| (n.at - 1, n.columns.len()));
            gone.reverse();
            for c in &gone {
                let index = if *c >= added.0 { c + added.1 } else { *c };
                grid.remove(index);
                ops.push(DocOp::DeleteColumn { table: id, index });
            }
            what.push(counted("delete", gone.len(), "column"));
        }
        if column_changes {
            // The table stays as wide as it was.
            let now: Twips = grid.iter().sum();
            if now > 0 && total > 0 {
                let part = |w: &Twips| (i64::from(*w) * i64::from(total) / i64::from(now)) as Twips;
                let grid: Vec<Twips> = grid.iter().map(|w| part(w).max(1)).collect();
                ops.push(DocOp::SetColumnWidths { table: id, grid });
            }
        }
        let mut label = format!("Table: {}", what.join(" and "));
        if let Some(name) = self.table_name(&table) {
            label.push_str(&format!(" in \u{201c}{name}\u{201d}"));
        }
        let mut details = json!({"table": id.0});
        if !new_cells.is_empty() {
            details["new_cells"] = Value::Array(new_cells);
        }
        self.propose(label, ops, vec![id], details)
    }

    /// The first text in a table, which tells the user which one is meant.
    fn table_name(&self, table: &Table) -> Option<String> {
        let blocks = table
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .flat_map(|c| &c.blocks);
        let texts = blocks.filter_map(|b| self.scratch.paragraph(*b));
        let mut texts = texts.map(|p| short(&p.text.text, 30));
        texts.find(|t| !t.is_empty())
    }

    pub(super) fn set_header(&mut self, args: HeaderArgs) -> Result<Value, String> {
        let kind = match args.place {
            PlaceArg::Header => HeaderKind::Header,
            PlaceArg::Footer => HeaderKind::Footer,
        };
        let name = match kind {
            HeaderKind::Header => "header",
            HeaderKind::Footer => "footer",
        };
        let text = checked_text(&args.text)?;
        if text.contains(ed_model::doc::OBJECT) || text.contains('\u{C}') {
            return Err("A header or footer takes plain text, {page} and {pages}.".into());
        }
        let align = args.align.map(AlignArg::model);
        // The style of what is there, or Word's own.
        let old = self.headers_text(kind);
        let style = |doc: &Doc| {
            let word = if kind == HeaderKind::Header {
                "header"
            } else {
                "footer"
            };
            doc.style_named(word).map(|s| s.id.clone())
        };
        let format = ParaFormat {
            style: style(&self.scratch),
            align,
            ..ParaFormat::default()
        };
        let mut ids = Ids::new(&mut self.scratch);
        let mut blocks = Fragment::default();
        for line in text.split('\n') {
            let id = BlockId(ids.next());
            blocks.top.push(id);
            blocks.blocks.push((
                id,
                Block::Paragraph(Paragraph {
                    text: with_page_fields(line),
                    format: format.clone(),
                }),
            ));
        }
        // All sections use the header of the first one that has its own.
        let doc = &self.scratch;
        let mut ops = Vec::new();
        for place in doc.headers() {
            if place.kind == kind && place.pages == HeaderPages::Default {
                ops.extend(doc.remove_header(place));
            }
        }
        let first = doc.sections()[0];
        if !text.trim().is_empty() {
            ops.push(DocOp::InsertBlocks {
                parent: Container::Header(HeaderPlace::new(first, kind, HeaderPages::Default)),
                after: None,
                blocks,
            });
        }
        if ops.is_empty() {
            return Err(format!("There is no {name} to remove."));
        }
        let label = match (text.trim().is_empty(), old.is_empty()) {
            (true, _) => format!("Remove the {name}"),
            (_, true) => format!("Add a {name}: {}", short(&text, 40)),
            _ => format!("Change the {name} to {}", short(&text, 40)),
        };
        let mut details = json!({});
        if !old.is_empty() {
            details["replaces"] = json!(old);
        }
        let own_first = doc.section_page(first).is_some_and(|p| p.first_page);
        if own_first || doc.page.even_and_odd {
            details["note"] = json!(format!(
                "The first page or even pages have a {name} of their own, which stays as it is."
            ));
        }
        self.propose(label, ops, Vec::new(), details)
    }

    /// The text of the usual headers or footers.
    pub(super) fn headers_text(&self, kind: HeaderKind) -> String {
        let doc = &self.scratch;
        let mut out: Vec<String> = Vec::new();
        for place in doc.headers() {
            if place.kind != kind || place.pages != HeaderPages::Default {
                continue;
            }
            let ids = doc.blocks_within(Container::Header(place));
            for p in ids.iter().filter_map(|b| doc.paragraph(*b)) {
                let line = shown_fields(&p.text);
                if !line.trim().is_empty() && !out.contains(&line) {
                    out.push(line);
                }
            }
        }
        short(&out.join(" / "), 400)
    }

    pub(super) fn replace_everywhere(&mut self, args: EverywhereArgs) -> Result<Value, String> {
        let new = checked_text(&args.text)?;
        if args.find.trim().is_empty() {
            return Err("find is empty. Give the exact words to replace.".into());
        }
        if new.contains('\n') || new.contains(ed_model::doc::OBJECT) {
            return Err("text must be on one line, without objects.".into());
        }
        let whole = args.whole_words;
        let mut ops = Vec::new();
        let mut blocks = Vec::new();
        let mut examples = Vec::new();
        let (mut count, mut inside) = (0, 0);
        let doc = &self.scratch;
        for story in doc.stories() {
            if matches!(story, Container::Comment(_)) {
                continue;
            }
            for id in doc.blocks_within(story) {
                let Some(p) = doc.paragraph(id) else { continue };
                let text = &p.text.text;
                let mut found = match args.match_case {
                    true => occurrences(text, &args.find),
                    false => find_any_case(text, &args.find),
                };
                let all = found.len();
                if whole {
                    found.retain(|r| whole_word(text, r));
                }
                inside += all - found.len();
                if found.is_empty() {
                    continue;
                }
                count += found.len();
                if count > MAX_REPLACED {
                    return Err(format!("There are more than {MAX_REPLACED} places."));
                }
                let mut edits = Vec::new();
                for r in &found {
                    // Only what differs changes, so formatting stays.
                    let old = &text[r.clone()];
                    if old != new {
                        let parts = crate::rewrite::diff_words(old, &new);
                        edits.extend(parts.into_iter().map(|e| crate::rewrite::TextEdit {
                            range: r.start + e.range.start..r.start + e.range.end,
                            text: e.text,
                        }));
                    }
                }
                if edits.is_empty() {
                    continue;
                }
                if examples.len() < 5 {
                    let now = apply_edits(&p.text, &edits).text;
                    examples.push(json!({"block": id.0, "reads_now": short(&now, 120)}));
                }
                ops.extend(text_ops(id, p, &edits));
                blocks.push(id);
            }
        }
        let find = short(&args.find, 40);
        if ops.is_empty() {
            return Err(match (count, inside) {
                (0, 0) => format!("\u{201c}{find}\u{201d} does not occur in the document."),
                (0, n) => format!(
                    "\u{201c}{find}\u{201d} occurs only inside longer words, {n} times. Set whole_words to false to change those."
                ),
                _ => "The document already reads so.".to_owned(),
            });
        }
        let label = format!(
            "Replace \u{201c}{find}\u{201d} with \u{201c}{}\u{201d} in {count} {}",
            short(&new, 40),
            if count == 1 { "place" } else { "places" }
        );
        let mut details = json!({"places": count, "examples": examples});
        if inside > 0 {
            details["not_changed"] = json!(format!(
                "{inside} more inside longer words. Set whole_words to false to change those too."
            ));
        }
        self.propose(label, ops, blocks, details)
    }

    pub(super) fn add_notes(&mut self, args: NotesArgs) -> Result<Value, String> {
        self.each(args.changes, Self::add_note)
    }

    fn add_note(&mut self, note: NoteArgs) -> Result<Value, String> {
        let text = checked_text(&note.text)?;
        if text.trim().is_empty() || text.contains(['\u{C}', ed_model::doc::OBJECT]) {
            return Err("text must be the plain text of the comment or note.".into());
        }
        let (id, p) = self.paragraph(note.block)?;
        let range = match &note.on {
            None => 0..p.text.len(),
            Some(words) => match occurrences(&p.text.text, words).as_slice() {
                [one] => one.clone(),
                // Its message says what to do.
                _ => {
                    replace_found(&p.text.text, words, "", false)?;
                    return Err("on must be words of the paragraph.".into());
                }
            },
        };
        let about = short(&p.text.text[range.clone()], 40);
        let (from, to) = (Pos::new(id, range.start), Pos::new(id, range.end));
        let doc = &mut self.scratch;
        let (made, what) = match note.kind {
            NoteArg::Comment => {
                let info = CommentInfo {
                    author: self.author.clone(),
                    date: Some(utc_text()),
                    ..CommentInfo::default()
                };
                let made = doc.add_comment(from, to, info, &text).map(|m| m.1);
                (made, "Comment")
            }
            NoteArg::Footnote => {
                let made = doc.add_note(NoteKind::Footnote, to, &text).map(|m| m.1);
                (made, "Footnote")
            }
            NoteArg::Endnote => {
                let made = doc.add_note(NoteKind::Endnote, to, &text).map(|m| m.1);
                (made, "Endnote")
            }
        };
        let mut ops = made.map_err(|e| format!("The document does not allow this: {e}."))?;
        self.renew_ids(&mut ops);
        let label = match about.is_empty() {
            true => format!("{what}: {}", short(&text, 60)),
            false => format!("{what} on \u{201c}{about}\u{201d}: {}", short(&text, 60)),
        };
        self.propose(label, ops, vec![id], json!({"block": id.0}))
    }

    /// Gives new blocks ids that are clear of any the user makes meanwhile.
    fn renew_ids(&mut self, ops: &mut [DocOp]) {
        let mut ids = Ids::new(&mut self.scratch);
        for op in ops {
            let DocOp::InsertBlocks { blocks, .. } = op else {
                continue;
            };
            for (old, _) in &mut blocks.blocks {
                let new = BlockId(ids.next());
                blocks
                    .top
                    .iter_mut()
                    .filter(|t| *t == old)
                    .for_each(|t| *t = new);
                *old = new;
            }
        }
    }

    pub(super) fn change_styles(&mut self, args: LooksArgs) -> Result<Value, String> {
        if args.changes.len() > MAX_CHANGES {
            return Err(format!("One call changes at most {MAX_CHANGES} styles."));
        }
        let mut ops: Vec<DocOp> = Vec::new();
        let mut names = Vec::new();
        let old = &self.scratch.theme;
        let mut theme = old.clone();
        if let Some(name) = &args.theme_colors {
            let names = COLOR_SETS.map(|s| s.0);
            let (name, colors) = COLOR_SETS[named("theme_colors", name, &names)?];
            theme = theme.with_colors(name, colors);
        }
        if let Some(name) = &args.theme_fonts {
            let names = FONT_SETS.map(|s| s.0);
            let (name, headings, text) = FONT_SETS[named("theme_fonts", name, &names)?];
            theme = theme.with_fonts(name, headings, text);
        }
        if theme != *old {
            ops.push(DocOp::SetTheme(Box::new(theme)));
            names.push("the theme".to_owned());
        }
        // Before the changes to styles, which build on it.
        if let Some(on) = args.number_headings {
            let made = self.headings_numbered(on);
            if !made.is_empty() {
                names.push("the numbers of headings".to_owned());
            }
            ops.extend(made);
        }
        for look in &args.changes {
            let (id, name) = self.style_or_builtin(&look.style, &mut ops)?;
            let pending = ops.iter().rev().find_map(|op| match op {
                DocOp::SetStyle { id: s, style } if *s == id => style.clone(),
                _ => None,
            });
            let old = pending.or_else(|| self.scratch.styles.get(&id).cloned());
            let mut new = old.ok_or_else(|| format!("There is no style '{name}'."))?;
            let mut chars = Vec::new();
            for (value, plain, complex) in [
                (
                    look.bold,
                    CharProp::Bold as fn(_) -> _,
                    CharProp::BoldCs as fn(_) -> _,
                ),
                (look.italic, CharProp::Italic, CharProp::ItalicCs),
            ] {
                if value.is_some() {
                    chars.extend([plain(value), complex(value)]);
                }
            }
            if let Some(points) = look.size {
                if !(1.0..=1638.0).contains(&points) {
                    return Err("size is in points, from 1 to 1638.".into());
                }
                let half = Some((points * 2.0).round() as u32);
                chars.extend([CharProp::Size(half), CharProp::SizeCs(half)]);
            }
            if let Some(font) = &look.font {
                chars.push(CharProp::Font(Some(FontRef::Name(font_name(font)?))));
            }
            if let Some(color) = &look.color {
                let rgb = parse_color(color)?;
                chars.push(CharProp::Color(Some(rgb.map_or(Color::Auto, Color::Rgb))));
            }
            let mut para = Vec::new();
            if let Some(align) = look.align {
                para.push(ParaProp::Align(Some(align.model())));
            }
            if let Some(points) = look.space_before {
                para.push(ParaProp::SpaceBefore(Some(twips("space_before", points)?)));
            }
            if let Some(points) = look.space_after {
                para.push(ParaProp::SpaceAfter(Some(twips("space_after", points)?)));
            }
            if let Some(lines) = look.line_spacing {
                para.push(ParaProp::LineSpacing(Some(line_spacing(lines)?)));
            }
            if chars.is_empty() && para.is_empty() {
                return Err(format!(
                    "Say what should change in the style {name}, such as size."
                ));
            }
            chars.iter().for_each(|p| new.chars.apply(p));
            para.iter().for_each(|p| new.para.apply(p));
            if self.scratch.styles.get(&id) == Some(&new) {
                continue;
            }
            ops.push(DocOp::SetStyle {
                id,
                style: Some(new),
            });
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if ops.is_empty() {
            let given = !args.changes.is_empty()
                || args.theme_colors.is_some()
                || args.theme_fonts.is_some()
                || args.number_headings.is_some();
            return Err(match given {
                true => "The styles already look so. Nothing was proposed.".into(),
                false => {
                    "Give changes to styles, theme_colors, theme_fonts or number_headings.".into()
                }
            });
        }
        let label = format!("Change the look of {}", short(&names.join(", "), 80));
        let note = "All paragraphs of these styles change, except where they have formatting of their own.";
        self.propose(label, ops, Vec::new(), json!({ "note": note }))
    }

    fn headings_numbered(&self, on: bool) -> Vec<DocOp> {
        let doc = &self.scratch;
        let style = |level: usize| doc.style_named(&format!("heading {level}"));
        if on {
            let used = (1..=9).rev().find(|l| style(*l).is_some());
            let mut levels = ListPreset::Headings.levels();
            levels.truncate(used.unwrap_or(0).max(3));
            return doc.number_headings(levels);
        }
        let numbered = (1..=9).filter_map(style);
        let plain = numbered.filter(|s| s.para.list.is_some()).map(|s| {
            let mut new = s.clone();
            new.para.list = None;
            new.para.list_level = None;
            DocOp::SetStyle {
                id: s.id.clone(),
                style: Some(new),
            }
        });
        plain.collect()
    }

    /// Comments and notes, headers and footers, for reading.
    pub(super) fn surroundings(&self, out: &mut Map<String, Value>) {
        for (name, kind) in [
            ("header", HeaderKind::Header),
            ("footer", HeaderKind::Footer),
        ] {
            let text = self.headers_text(kind);
            if !text.is_empty() {
                out.insert(name.into(), json!(text));
            }
        }
        let doc = &self.scratch;
        let comments: Vec<Value> = doc
            .comments()
            .take(MAX_MATCHES)
            .map(|id| {
                let author = doc.comment(id).map(|c| c.author).unwrap_or_default();
                let text = short(&doc.story_text(Container::Comment(id)), 300);
                json!({"author": short(&author, 60), "text": text})
            })
            .collect();
        if !comments.is_empty() {
            out.insert("comments".into(), json!(comments));
        }
        let notes = doc.stories().into_iter();
        let notes = notes.filter(|s| matches!(s, Container::Note(_)));
        let notes = notes.map(|s| short(&doc.story_text(s), 300));
        let notes = notes.filter(|t| !t.trim().is_empty());
        let notes: Vec<String> = notes.take(MAX_MATCHES).collect();
        if !notes.is_empty() {
            out.insert("footnotes_and_endnotes".into(), json!(notes));
        }
    }
}

pub(super) fn font_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err("font must be a font name, such as Calibri.".into());
    }
    Ok(name.to_owned())
}

fn utc_text() -> String {
    let t = crate::session::utc_now();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:00Z",
        t.year, t.month, t.day, t.hour, t.minute
    )
}

/// The place `at` for something new, from 1 to one past the last, from 0.
fn position(field: &str, at: usize, count: usize) -> Result<usize, String> {
    if at == 0 || at > count + 1 {
        return Err(format!(
            "{field}: at counts from 1: the new ones go before what stands there now. Use {} to add them at the end.",
            count + 1
        ));
    }
    Ok(at - 1)
}

/// Rows or columns counted from 1, as sorted places from 0.
fn positions(field: &str, all: &[usize], count: usize) -> Result<Vec<usize>, String> {
    if let Some(wrong) = all.iter().find(|n| **n == 0 || **n > count) {
        return Err(format!(
            "{field}: there is no {wrong}. They count from 1 to {count}."
        ));
    }
    let mut all: Vec<usize> = all.iter().map(|n| n - 1).collect();
    all.sort_unstable();
    all.dedup();
    Ok(all)
}

fn counted(verb: &str, n: usize, what: &str) -> String {
    match n {
        1 => format!("{verb} a {what}"),
        n => format!("{verb} {n} {what}s"),
    }
}

/// Widths that add up to `total`, more for columns with longer text.
fn column_widths(texts: &[Vec<String>], total: Twips) -> Vec<Twips> {
    let columns = texts.first().map_or(0, Vec::len);
    let longest = |c: usize| {
        let lengths = texts.iter().map(|r| r[c].chars().count());
        lengths.max().unwrap_or(0).clamp(6, 40) as Twips
    };
    let parts: Vec<Twips> = (0..columns).map(longest).collect();
    let all: Twips = parts.iter().sum::<Twips>().max(1);
    let widths = parts.iter().map(|p| (total * p / all).max(LEAST_COLUMN));
    widths.collect()
}

/// The ids of the paragraphs in each cell of a row.
fn row_json(row: &Row) -> Value {
    let cells = row.cells.iter();
    cells
        .map(|c| json!(c.blocks.first().map(|b| b.0)))
        .collect()
}

fn cells_json(table: &Table) -> Value {
    table.rows.iter().take(50).map(row_json).collect()
}

/// `{page}` and `{pages}` become fields.
fn with_page_fields(line: &str) -> RichText {
    let mut out = RichText::default();
    let mut rest = line;
    while let Some(i) = rest.find("{page") {
        let field = [
            ("{page}", PageField::Page),
            ("{pages}", PageField::PageCount),
        ]
        .into_iter()
        .find(|(name, _)| rest[i..].starts_with(name));
        let Some((name, field)) = field else {
            out.push_str(&rest[..i + 1], CharFormat::default());
            rest = &rest[i + 1..];
            continue;
        };
        out.push_str(&rest[..i], CharFormat::default());
        out.push_object(field.inline(), CharFormat::default());
        rest = &rest[i + name.len()..];
    }
    out.push_str(rest, CharFormat::default());
    out
}

fn shown_fields(text: &RichText) -> String {
    let mut objects = text.objects.iter();
    let mut out = String::new();
    for c in text.text.chars() {
        if c != ed_model::doc::OBJECT {
            out.push(c);
            continue;
        }
        let field = objects.next().and_then(|o| match o {
            ed_model::doc::Inline::Opaque(o) => o.page_field(),
            _ => None,
        });
        out.push_str(match field {
            Some(PageField::Page) => "{page}",
            Some(PageField::PageCount) => "{pages}",
            None => "[object]",
        });
    }
    out
}

/// Whether nothing but spaces and signs stands beside `at`.
fn whole_word(text: &str, at: &std::ops::Range<usize>) -> bool {
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    let (before, found, after) = (&text[..at.start], &text[at.clone()], &text[at.end..]);
    !(letter(before.chars().next_back()) && letter(found.chars().next())
        || letter(found.chars().next_back()) && letter(after.chars().next()))
}

/// [`occurrences`] whatever the case. Lower case may be longer, so each of
/// its bytes keeps where it came from.
fn find_any_case(text: &str, find: &str) -> Vec<std::ops::Range<usize>> {
    let find = find.to_lowercase();
    let mut lower = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            lower.push(l);
            from.resize(lower.len(), i);
        }
    }
    from.push(text.len());
    let found = occurrences(&lower, &find).into_iter();
    let found = found.map(|r| {
        // The end is after the last character that was found.
        let last = from[r.end - 1];
        let len = text[last..].chars().next().map_or(0, char::len_utf8);
        from[r.start]..last + len
    });
    // Half of a character that grew is no match.
    let mut end = 0;
    found
        .filter(|r| {
            let apart = r.start >= end && text[r.clone()].to_lowercase() == find;
            if apart {
                end = r.end;
            }
            apart
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Arguments and schemas

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InsertTableArgs {
    rows: Vec<Vec<Value>>,
    header: Option<bool>,
    after: Option<u64>,
    before: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangeTableArgs {
    table: u64,
    insert_rows: Option<NewRows>,
    #[serde(default)]
    delete_rows: Vec<usize>,
    insert_columns: Option<NewColumns>,
    #[serde(default)]
    delete_columns: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRows {
    at: usize,
    rows: Vec<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewColumns {
    at: usize,
    columns: Vec<Vec<Value>>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PlaceArg {
    Header,
    Footer,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HeaderArgs {
    place: PlaceArg,
    text: String,
    align: Option<AlignArg>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EverywhereArgs {
    find: String,
    text: String,
    #[serde(default = "yes")]
    match_case: bool,
    #[serde(default = "yes")]
    whole_words: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum NoteArg {
    Comment,
    Footnote,
    Endnote,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NotesArgs {
    changes: Vec<NoteArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteArgs {
    kind: NoteArg,
    block: u64,
    on: Option<String>,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LooksArgs {
    #[serde(default)]
    changes: Vec<LookArgs>,
    theme_colors: Option<String>,
    theme_fonts: Option<String>,
    number_headings: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookArgs {
    style: String,
    font: Option<String>,
    size: Option<f64>,
    color: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    align: Option<AlignArg>,
    space_before: Option<f64>,
    space_after: Option<f64>,
    line_spacing: Option<f64>,
}

/// The place of a name in a list, whatever its case.
fn named(field: &str, name: &str, all: &[&str]) -> Result<usize, String> {
    let same = |n: &&str| n.eq_ignore_ascii_case(name.trim());
    all.iter()
        .position(same)
        .ok_or_else(|| format!("{field} is one of: {}.", all.join(", ")))
}

/// Name, description and arguments of the tools in this file.
pub(super) fn schemas() -> Vec<(&'static str, String, Value)> {
    let id = |what: &str| json!({"type": "integer", "description": what});
    let cells = json!({"type": "array", "items": {"type": ["string", "number", "null"]}});
    let numbers = json!({"type": "array", "items": {"type": "integer", "minimum": 1}, "description": "Counted from 1, as the table is now."});
    let at = json!({"type": "integer", "minimum": 1, "description": "The new ones go before the one that is number at now, counted from 1; one more than there are for the end."});
    let align = json!({"type": "string", "enum": ["left", "center", "right", "justify"]});
    let flag = json!({"type": "boolean"});
    let points = json!({"type": "number", "description": "In points."});
    vec![
        (
            "replace_everywhere",
            "Replace words in the whole document at once, tables, headers and notes included, such as a name.".into(),
            object(
                json!({
                    "find": {"type": "string", "description": "The exact words."},
                    "text": {"type": "string", "description": "The new words."},
                    "match_case": {"type": "boolean", "description": "Default true."},
                    "whole_words": {"type": "boolean", "description": "Leave longer words that contain find alone. Default true."},
                }),
                &["find", "text"],
            ),
        ),
        (
            "insert_table",
            format!("Insert a table with its texts, at most {MAX_COLUMNS} columns and {MAX_TABLE_CELLS} cells, after or before a block or at the end. Columns of numbers are aligned right."),
            object(
                json!({
                    "rows": {"type": "array", "minItems": 1, "description": "The texts row by row.", "items": cells},
                    "header": {"type": "boolean", "description": "The first row holds headings, shown bold. Default true."},
                    "after": id("Insert after this block."),
                    "before": id("Insert before this block instead."),
                }),
                &["rows"],
            ),
        ),
        (
            "change_table",
            "Add or delete rows or columns of a table. To change the text of a cell, use replace_text with the id of its paragraph.".into(),
            object(
                json!({
                    "table": id("Id of the table."),
                    "insert_rows": object(json!({"at": at, "rows": {"type": "array", "minItems": 1, "items": cells}}), &["at", "rows"]),
                    "delete_rows": numbers,
                    "insert_columns": object(json!({"at": at, "columns": {"type": "array", "minItems": 1, "description": "Each column is its texts from top to bottom.", "items": cells}}), &["at", "columns"]),
                    "delete_columns": numbers,
                }),
                &["table"],
            ),
        ),
        (
            "set_header_footer",
            "Set the text at the top or bottom of every page. {page} and {pages} stand for the page number and the number of pages.".into(),
            object(
                json!({
                    "place": {"type": "string", "enum": ["header", "footer"]},
                    "text": {"type": "string", "description": "Such as: Page {page} of {pages}. Empty to remove it."},
                    "align": align,
                }),
                &["place", "text"],
            ),
        ),
        (
            "add_notes",
            "Add comments, footnotes or endnotes, all in one call. Comments suit remarks and questions about the text.".into(),
            changes(
                json!({
                    "kind": {"type": "string", "enum": ["comment", "footnote", "endnote"]},
                    "block": id("Id of the paragraph."),
                    "on": {"type": "string", "description": "The exact words it is about. Default: the whole paragraph."},
                    "text": {"type": "string", "description": "What it says."},
                }),
                &["kind", "block", "text"],
            ),
        ),
        (
            "change_styles",
            "Change how paragraph styles look, which changes every paragraph that has them: the best way to give the whole document another look. Normal is the style of body text.".into(),
            with_more(changes(
                json!({
                    "style": {"type": "string", "description": "Name of a paragraph style."},
                    "font": {"type": "string"},
                    "size": points,
                    "color": {"type": "string", "description": "#RRGGBB, or none for automatic."},
                    "bold": flag,
                    "italic": flag,
                    "align": align,
                    "space_before": points,
                    "space_after": points,
                    "line_spacing": {"type": "number", "description": "In lines, such as 1.15."},
                }),
                &["style"],
            )),
        ),
    ]
}

/// The arguments of `change_styles` beside the list of styles.
fn with_more(mut schema: Value) -> Value {
    let colors = COLOR_SETS.map(|s| s.0);
    let fonts = FONT_SETS.map(|s| s.0);
    let more = &mut schema["properties"];
    more["theme_colors"] = json!({"type": "string", "enum": colors, "description": "Colors of the whole document that have no color of their own."});
    more["theme_fonts"] =
        json!({"type": "string", "enum": fonts, "description": "Fonts of headings and text."});
    more["number_headings"] = json!({"type": "boolean", "description": "Number the headings 1, 1.1, 1.1.1, or stop that."});
    schema["required"] = json!([]);
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_whatever_their_case() {
        let text = "İstanbul, ISTANBUL and istanbul; पोखरा";
        let found = find_any_case(text, "istanbul");
        let words: Vec<&str> = found.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(words, ["ISTANBUL", "istanbul"]);
        assert_eq!(find_any_case(text, "पोखरा").len(), 1);
        assert!(find_any_case("", "a").is_empty());
    }

    #[test]
    fn longer_words_are_told_apart() {
        let at = |text: &str, find: &str| {
            let i = text.find(find).unwrap();
            whole_word(text, &(i..i + find.len()))
        };
        assert!(at("the cat.", "cat"));
        assert!(!at("category", "cat"));
        assert!(!at("a concat", "cat"));
        assert!(at("पोखरा, नेपाल", "पोखरा"));
        assert!(!at("पोखरामा", "पोखरा"));
        // Signs at the ends of what is found need no space.
        assert!(at("a(c)b", "(c)"));
    }

    #[test]
    fn widths_follow_the_text_and_fill_the_page() {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let widths = column_widths(&[row("a", &"b".repeat(18))], 9_600);
        assert_eq!(widths, [2_400, 7_200]);
    }

    #[test]
    fn page_fields_stand_in_the_text() {
        let line = with_page_fields("Page {page} of {pages} {pagers}");
        assert_eq!(line.text, "Page \u{FFFC} of \u{FFFC} {pagers}");
        assert_eq!(shown_fields(&line), "Page {page} of {pages} {pagers}");
        line.check().unwrap();
    }

    #[test]
    fn thousands_are_set_apart_as_in_the_text() {
        use Thousands::*;
        for (text, threes, lakhs) in [
            ("3400", "3,400", "3,400"),
            ("25500 rupees", "25,500 rupees", "25,500 rupees"),
            ("1250000", "1,250,000", "12,50,000"),
            ("Rs 1250000.50", "Rs 1,250,000.50", "Rs 12,50,000.50"),
            ("२५५००", "२५,५००", "२५,५००"),
            ("3,400", "3,400", "3,400"),
            ("850", "850", "850"),
            ("Spring", "Spring", "Spring"),
        ] {
            assert_eq!(set_apart(text, Threes), threes);
            assert_eq!(set_apart(text, Lakhs), lakhs);
        }
        assert!(may_be_year("2026") && may_be_year("२०८३") && !may_be_year("3400"));
        let said = |text: &str| {
            let mut doc = ed_model::doc::Doc::default();
            let p = Paragraph::new(text, ParaFormat::default());
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
            thousands(&doc)
        };
        assert_eq!(said("It costs 13,600 rupees, in 2026."), Some(Threes));
        assert_eq!(said("जम्मा १२,५०,००० रुपैयाँ"), Some(Lakhs));
        assert_eq!(said("On 3, 4 and 5 May 2026 for 1300 people"), None);
    }

    #[test]
    fn numbers_are_known() {
        for t in ["1,200", "Rs 350", "-4.5%", "१२०", "(300)"] {
            assert!(is_number(t), "{t}");
        }
        for t in ["", "tea", "2 cups", "-"] {
            assert!(!is_number(t), "{t}");
        }
    }
}
