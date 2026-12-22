//! The spreadsheet tools the model may call.
//!
//! Every request works on a scratch copy of the workbook. Reading tools read
//! the copy. Editing tools never touch the user's workbook: each call becomes
//! one suggestion in the app's [`Suggestions`] list, proposed against the copy
//! and then applied to the copy, so later calls in the same request can build
//! on it (write headers, then totals below them). Cells the request has
//! proposed are tracked and marked `"proposed": true` when read back.
//!
//! Suggestions recorded against the copy can be accepted against the real
//! workbook, because the copy started equal to it: each operation records the
//! content it expects, so one that depends on an earlier suggestion that was
//! not accepted (such as cells on a proposed new sheet) is refused as a
//! conflict instead of being applied wrongly.

use std::collections::{BTreeMap, BTreeSet};

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_formula::{DateTime, column_name, number_to_text, parse_column};
use ed_model::history::Document;
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Style, StyleId, Workbook};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS, SheetError, SheetOp};
use ed_model::suggest::{SuggestError, SuggestionId, Suggestions};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::address::{
    Range, area_name, cell_name, parse_cell, parse_range, quote_sheet, range_name, sheet_arg,
};
use crate::formula::{Source, check_formula, rewrite_formula};

/// Most cells one `set_cells` call may set.
pub const MAX_SET_CELLS: usize = 2_000;
/// Most cells one formatting or clearing call may change.
pub const MAX_EDIT_CELLS: u64 = 20_000;
/// Most non-empty cells one `read_range` call returns.
pub const MAX_READ_CELLS: usize = 400;
/// Most matches `find` returns.
pub const MAX_FIND_RESULTS: usize = 100;
/// Most rows or columns one insert or delete may cover.
pub const MAX_BAND: u32 = 10_000;
const MAX_TEXT_CHARS: usize = 500;
const MAX_SINGLE_CELL_CHARS: usize = 20_000;
const OUTLINE_TEXT_CHARS: usize = 60;
const OUTLINE_COLS: u32 = 30;
const OUTLINE_SHEETS: usize = 100;
const MAX_NUMBER_FORMAT: usize = 255;

const NOT_ACCEPTED: &str = "Proposed only: the user has not accepted it yet, and the workbook is unchanged until they do. Later tools in this request see it, marked as proposed.";

/// One suggestion made during a request.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: SuggestionId,
    /// Short label, also the suggestion's label: "Set Budget!A1:B3".
    pub label: String,
}

/// Cells and sheets proposed during this request, at their current places in
/// the scratch copy.
#[derive(Default)]
struct Marks {
    cells: BTreeSet<(usize, CellRef)>,
    new_sheets: BTreeSet<usize>,
    renamed: BTreeMap<usize, String>,
}

impl Marks {
    /// Records `op` before it is applied to `workbook`.
    fn record(&mut self, op: &SheetOp, workbook: &Workbook) {
        match op {
            SheetOp::SetCell { sheet, at, .. } | SheetOp::SetStyle { sheet, at, .. } => {
                self.cells.insert((*sheet, *at));
            }
            SheetOp::Insert {
                sheet,
                axis,
                at,
                count,
                ..
            } => self.shift(*sheet, *axis, *at, i64::from(*count)),
            SheetOp::Delete {
                sheet,
                axis,
                at,
                count,
                ..
            } => self.shift(*sheet, *axis, *at, -i64::from(*count)),
            SheetOp::AddSheet { index, .. } => {
                let up = |i: usize| if i >= *index { i + 1 } else { i };
                self.cells = self.cells.iter().map(|&(s, at)| (up(s), at)).collect();
                self.new_sheets = self.new_sheets.iter().map(|&s| up(s)).collect();
                self.renamed = std::mem::take(&mut self.renamed)
                    .into_iter()
                    .map(|(s, name)| (up(s), name))
                    .collect();
                self.new_sheets.insert(*index);
            }
            SheetOp::RenameSheet { index, .. } => {
                if let Some(sheet) = workbook.sheets.get(*index)
                    && !self.new_sheets.contains(index)
                {
                    self.renamed
                        .entry(*index)
                        .or_insert_with(|| sheet.name.clone());
                }
            }
            _ => {}
        }
    }

    /// Moves marks on `axis` from `at` on by `by`; a negative `by` first
    /// drops the marks in the deleted band.
    fn shift(&mut self, sheet: usize, axis: Axis, at: u32, by: i64) {
        let of = |p: CellRef| match axis {
            Axis::Rows => p.row,
            Axis::Cols => p.col,
        };
        let end = i64::from(at) - by.min(0);
        self.cells = std::mem::take(&mut self.cells)
            .into_iter()
            .filter_map(|(s, p)| {
                let v = i64::from(of(p));
                if s != sheet || v < i64::from(at) {
                    return Some((s, p));
                }
                if by < 0 && v < end {
                    return None;
                }
                let v = u32::try_from(v + by).ok()?;
                Some((
                    s,
                    match axis {
                        Axis::Rows => CellRef { row: v, ..p },
                        Axis::Cols => CellRef { col: v, ..p },
                    },
                ))
            })
            .collect();
    }

    fn cell(&self, sheet: usize, at: CellRef) -> bool {
        self.cells.contains(&(sheet, at))
    }
}

/// The tools of one request: a scratch copy of the workbook and the list the
/// proposals go into.
pub struct Tools<'a> {
    scratch: Workbook,
    suggestions: &'a mut Suggestions<Workbook>,
    author: String,
    default_sheet: usize,
    now: DateTime,
    marks: Marks,
    proposals: Vec<Proposal>,
}

impl<'a> Tools<'a> {
    /// `workbook` is the copy to work on; the caller's workbook is never
    /// touched. Addresses without a sheet name refer to `default_sheet`.
    pub fn new(
        workbook: Workbook,
        suggestions: &'a mut Suggestions<Workbook>,
        author: impl Into<String>,
        default_sheet: usize,
        now: DateTime,
    ) -> Self {
        Self {
            scratch: workbook,
            suggestions,
            author: author.into(),
            default_sheet,
            now,
            marks: Marks::default(),
            proposals: Vec::new(),
        }
    }

    /// The copy with this request's proposals applied.
    pub fn scratch(&self) -> &Workbook {
        &self.scratch
    }

    /// Suggestions made so far in this request, oldest first.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// Runs one tool. Errors are messages for the model.
    pub fn call(&mut self, name: &str, arguments: &str) -> Result<Value, String> {
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(arguments)
                .map_err(|_| format!("The arguments for {name} were not valid JSON."))?
        };
        match name {
            "get_outline" => {
                let _: NoArgs = parse_args(name, args)?;
                Ok(self.outline(5))
            }
            "read_range" => self.read_range(parse_args(name, args)?),
            "find" => self.find(parse_args(name, args)?),
            "set_cells" => self.set_cells(parse_args(name, args)?),
            "clear_range" => self.clear_range(parse_args(name, args)?),
            "format_range" => self.format_range(parse_args(name, args)?),
            "insert_rows" => self.rows(parse_args(name, args)?, true),
            "delete_rows" => self.rows(parse_args(name, args)?, false),
            "insert_columns" => self.columns(parse_args(name, args)?, true),
            "delete_columns" => self.columns(parse_args(name, args)?, false),
            "add_sheet" => self.add_sheet(parse_args(name, args)?),
            "rename_sheet" => self.rename_sheet(parse_args(name, args)?),
            _ => Err(format!(
                "There is no tool named '{name}'. The tools are: {}.",
                TOOL_NAMES.join(", ")
            )),
        }
    }

    // -----------------------------------------------------------------------
    // Reading

    /// Sheets with used ranges, header rows, a few sample rows and counts.
    pub fn outline(&self, sample_rows: usize) -> Value {
        let wb = &self.scratch;
        let sheets: Vec<Value> = wb
            .sheets
            .iter()
            .enumerate()
            .take(OUTLINE_SHEETS)
            .map(|(i, sheet)| self.sheet_outline(i, sheet, sample_rows))
            .collect();
        let mut out = Map::new();
        out.insert("sheets".into(), Value::Array(sheets));
        if wb.sheets.len() > OUTLINE_SHEETS {
            out.insert(
                "more_sheets".into(),
                json!(wb.sheets.len() - OUTLINE_SHEETS),
            );
        }
        if let Some(sheet) = wb.sheets.get(self.default_sheet) {
            out.insert("active_sheet".into(), json!(sheet.name));
        }
        if !self.proposals.is_empty() {
            let labels: Vec<&str> = self.proposals.iter().map(|p| p.label.as_str()).collect();
            out.insert("proposed_in_this_request".into(), json!(labels));
            out.insert("note".into(), json!("Proposals are shown as if accepted and marked as proposed; the user has not accepted them yet."));
        }
        Value::Object(out)
    }

    fn sheet_outline(&self, index: usize, sheet: &Sheet, sample_rows: usize) -> Value {
        let mut out = Map::new();
        out.insert("name".into(), json!(sheet.name));
        if self.marks.new_sheets.contains(&index) {
            out.insert("proposed".into(), json!("new sheet"));
        }
        if let Some(old) = self.marks.renamed.get(&index) {
            out.insert("proposed_rename_from".into(), json!(old));
        }
        let content: Vec<(&CellRef, &Cell)> =
            sheet.cells.iter().filter(|(_, c)| has_content(c)).collect();
        let Some(extent) = used_extent(sheet) else {
            out.insert("empty".into(), json!(true));
            return Value::Object(out);
        };
        out.insert("used_range".into(), json!(area_name(extent.0, extent.1)));
        out.insert("cells".into(), json!(content.len()));
        let formulas = content.iter().filter(|(_, c)| c.formula.is_some()).count();
        out.insert("formulas".into(), json!(formulas));

        let mut rows: Vec<u32> = content.iter().map(|(p, _)| p.row).collect();
        rows.dedup();
        let row_cells = |row: u32| -> Map<String, Value> {
            content
                .iter()
                .filter(|(p, _)| p.row == row && p.col < extent.0.col + OUTLINE_COLS)
                .map(|(p, c)| {
                    let mut v = value_json(&c.value, OUTLINE_TEXT_CHARS);
                    if let Some(f) = &c.formula {
                        v = json!({"value": v, "formula": format!("={f}")});
                    }
                    (column_name(p.col), v)
                })
                .collect()
        };
        let first = rows[0];
        let header = rows.len() > 1
            && content
                .iter()
                .filter(|(p, _)| p.row == first)
                .all(|(_, c)| matches!(c.value, CellValue::Text(_)) && c.formula.is_none());
        let data_rows = if header {
            out.insert("header_row".into(), json!(first + 1));
            out.insert("headers".into(), Value::Object(row_cells(first)));
            &rows[1..]
        } else {
            &rows[..]
        };
        let samples: Vec<Value> = data_rows
            .iter()
            .take(sample_rows)
            .map(|&row| json!({"row": row + 1, "cells": row_cells(row)}))
            .collect();
        out.insert("sample_rows".into(), Value::Array(samples));
        if extent.1.col - extent.0.col >= OUTLINE_COLS {
            out.insert(
                "columns_shown".into(),
                json!(format!(
                    "{} to {}",
                    column_name(extent.0.col),
                    column_name(extent.0.col + OUTLINE_COLS - 1)
                )),
            );
        }
        let proposed = self.marks.cells.iter().filter(|(s, _)| *s == index).count();
        if proposed > 0 {
            out.insert("proposed_cells".into(), json!(proposed));
        }
        Value::Object(out)
    }

    fn read_range(&self, args: ReadRangeArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let range = parse_range(&args.range, wb, self.default_sheet)?;
        let sheet = &wb.sheets[range.sheet];
        let mut out = Map::new();
        out.insert("range".into(), json!(range_name(wb, &range)));
        let Some(extent) = used_extent(sheet) else {
            out.insert("cells".into(), json!([]));
            out.insert("note".into(), json!("The sheet is empty."));
            return Ok(Value::Object(out));
        };
        let Some(area) = clip(&range, extent) else {
            out.insert("cells".into(), json!([]));
            out.insert(
                "note".into(),
                json!(format!(
                    "Every cell in this range is empty. The used range of the sheet is {}.",
                    area_name(extent.0, extent.1)
                )),
            );
            return Ok(Value::Object(out));
        };
        let chars = if range.cell_count() == 1 {
            MAX_SINGLE_CELL_CHARS
        } else {
            MAX_TEXT_CHARS
        };
        let cells: Vec<(CellRef, &Cell)> = cells_in(sheet, &area)
            .filter(|(_, c)| has_content(c))
            .collect();
        let mut shown = &cells[..];
        let mut rest = Vec::new();
        if cells.len() > MAX_READ_CELLS {
            let cut = cells[MAX_READ_CELLS].0;
            if cells[0].0.row < cut.row {
                let keep = cells.iter().take_while(|(p, _)| p.row < cut.row).count();
                shown = &cells[..keep];
                rest.push(Range {
                    first: CellRef {
                        row: cut.row,
                        col: area.first.col,
                    },
                    ..area
                });
            } else {
                shown = &cells[..MAX_READ_CELLS];
                rest.push(Range {
                    first: cut,
                    last: CellRef {
                        row: cut.row,
                        col: area.last.col,
                    },
                    ..area
                });
                if cut.row < area.last.row {
                    rest.push(Range {
                        first: CellRef {
                            row: cut.row + 1,
                            col: area.first.col,
                        },
                        ..area
                    });
                }
            }
        }
        let list: Vec<Value> = shown
            .iter()
            .map(|(at, cell)| self.cell_json(range.sheet, *at, cell, args.content, chars))
            .collect();
        out.insert("cells".into(), Value::Array(list));
        if !rest.is_empty() {
            let names: Vec<String> = rest.iter().map(|r| range_name(wb, r)).collect();
            out.insert(
                "truncated".into(),
                json!(format!(
                    "Only the first {} non-empty cells are shown. Read the rest with read_range on {}.",
                    shown.len(),
                    names.join(", then ")
                )),
            );
        }
        if self
            .marks
            .cells
            .iter()
            .any(|(s, p)| *s == range.sheet && area.contains(*p))
        {
            out.insert("note".into(), json!("Cells marked proposed are suggestions from this request that the user has not accepted yet."));
        }
        Ok(Value::Object(out))
    }

    fn cell_json(
        &self,
        sheet: usize,
        at: CellRef,
        cell: &Cell,
        content: Content,
        chars: usize,
    ) -> Value {
        let mut out = Map::new();
        out.insert("cell".into(), json!(cell_name(at)));
        let formula = cell.formula.as_ref().map(|f| format!("={f}"));
        match (content, formula) {
            (Content::Formulas, Some(f)) => {
                out.insert("formula".into(), json!(f));
            }
            (Content::Both, Some(f)) => {
                out.insert("value".into(), value_json(&cell.value, chars));
                out.insert("formula".into(), json!(f));
            }
            _ => {
                out.insert("value".into(), value_json(&cell.value, chars));
            }
        }
        if content == Content::Both
            && let Some(format) = self.style_json(cell.style)
        {
            out.insert("format".into(), format);
        }
        if self.marks.cell(sheet, at) {
            out.insert("proposed".into(), json!(true));
        }
        Value::Object(out)
    }

    fn style_json(&self, id: StyleId) -> Option<Value> {
        let style = self.scratch.styles.get(id.0 as usize)?;
        let mut out = Map::new();
        if !style.number_format.is_empty() && style.number_format != "General" {
            out.insert("number_format".into(), json!(style.number_format));
        }
        if style.bold {
            out.insert("bold".into(), json!(true));
        }
        if style.italic {
            out.insert("italic".into(), json!(true));
        }
        if let Some(c) = style.font_color {
            out.insert("font_color".into(), json!(format!("#{c:06X}")));
        }
        if let Some(c) = style.fill_color {
            out.insert("fill_color".into(), json!(format!("#{c:06X}")));
        }
        (!out.is_empty()).then_some(Value::Object(out))
    }

    fn find(&self, args: FindArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let query = match &args.query {
            Value::Number(n) => Query::Number(n.as_f64().ok_or("The number is too large.")?),
            Value::String(text) if !text.trim().is_empty() => Query::Text(if args.match_case {
                text.clone()
            } else {
                text.to_lowercase()
            }),
            _ => return Err("query must be non-empty text or a number.".to_owned()),
        };
        let sheets: Vec<usize> = match &args.sheet {
            Some(name) => vec![sheet_arg(wb, Some(name), self.default_sheet)?],
            None => (0..wb.sheets.len()).collect(),
        };
        let mut matches = Vec::new();
        let mut total = 0usize;
        for s in sheets {
            for (at, cell) in &wb.sheets[s].cells {
                if !query.matches(cell, &args) {
                    continue;
                }
                total += 1;
                if matches.len() < MAX_FIND_RESULTS {
                    let mut m = Map::new();
                    let range = Range {
                        sheet: s,
                        first: *at,
                        last: *at,
                    };
                    m.insert("cell".into(), json!(range_name(wb, &range)));
                    m.insert(
                        "value".into(),
                        value_json(&cell.value, OUTLINE_TEXT_CHARS * 2),
                    );
                    if let Some(f) = &cell.formula {
                        m.insert("formula".into(), json!(format!("={f}")));
                    }
                    if self.marks.cell(s, *at) {
                        m.insert("proposed".into(), json!(true));
                    }
                    matches.push(Value::Object(m));
                }
            }
        }
        let mut out = json!({"matches": matches, "total": total});
        if total > matches.len() {
            out["note"] = json!(format!(
                "Only the first {MAX_FIND_RESULTS} matches are shown. Narrow the search with sheet or whole_cell."
            ));
        }
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // Editing: each call becomes one suggestion

    fn propose(&mut self, label: String, ops: Vec<SheetOp>) -> Result<SuggestionId, String> {
        let id = self
            .suggestions
            .propose(
                &mut self.scratch,
                label.clone(),
                self.author.clone(),
                ops.clone(),
            )
            .map_err(|error| match error {
                SuggestError::Failed { error, .. } => describe(&error),
                other => other.to_string(),
            })?;
        let mut inverses = Vec::with_capacity(ops.len());
        let mut marks = std::mem::take(&mut self.marks);
        for op in &ops {
            marks.record(op, &self.scratch);
            match self.scratch.apply(op) {
                Ok(inverse) => inverses.push(inverse),
                Err(error) => {
                    // Not expected: `propose` just applied the same operations.
                    for inverse in inverses.iter().rev() {
                        let _ = self.scratch.apply(inverse);
                    }
                    self.suggestions.reject(id);
                    return Err(describe(&error));
                }
            }
        }
        self.marks = marks;
        self.proposals.push(Proposal { id, label });
        Ok(id)
    }

    fn proposed(&self, id: SuggestionId, label: &str, details: Value) -> Value {
        let mut out = json!({
            "proposed": label,
            "suggestion": id.0,
            "status": NOT_ACCEPTED,
        });
        if let (Value::Object(out), Value::Object(details)) = (&mut out, details) {
            out.extend(details);
        }
        out
    }

    fn set_cells(&mut self, args: SetCellsArgs) -> Result<Value, String> {
        let start = parse_cell(&args.start, &self.scratch, self.default_sheet)?;
        let count: usize = args.rows.iter().map(Vec::len).sum();
        if count > MAX_SET_CELLS {
            return Err(format!(
                "{count} cells is too many for one call; the limit is {MAX_SET_CELLS}. Split the block into several set_cells calls."
            ));
        }
        let sheet = start.sheet;
        let wb = &self.scratch;
        let mut source = Source::new(wb);
        let mut ops = Vec::new();
        let mut formulas = Vec::new();
        let mut overwritten = Vec::new();
        let (mut last_row, mut last_col) = (start.first.row, start.first.col);
        for (r, row) in args.rows.iter().enumerate() {
            for (c, input) in row.iter().enumerate() {
                let at = offset(start.first, r, c).ok_or_else(|| {
                    "The block runs past the last row or column of the sheet.".to_owned()
                })?;
                let place = || format!("Cell {}: ", cell_name(at));
                let Some(input) = read_input(input).map_err(|e| place() + &e)? else {
                    continue;
                };
                let old = wb.sheets[sheet].cells.get(&at);
                let style = old.map_or(StyleId::default(), |c| c.style);
                let cell = match input {
                    Input::Clear if style == StyleId::default() => None,
                    Input::Clear => Some(Cell {
                        style,
                        ..Cell::default()
                    }),
                    Input::Value(value) => Some(Cell {
                        value,
                        formula: None,
                        style,
                        ..Cell::default()
                    }),
                    Input::Formula(text) => {
                        let formula = check_formula(&text, wb).map_err(|e| place() + &e)?;
                        let value = source.evaluate(&formula, sheet, at, self.now);
                        formulas.push(json!({
                            "cell": cell_name(at),
                            "formula": format!("={formula}"),
                            "value": value_json(&value, OUTLINE_TEXT_CHARS),
                        }));
                        Some(Cell {
                            value,
                            formula: Some(formula),
                            style,
                            ..Cell::default()
                        })
                    }
                };
                let value = cell.as_ref().map_or(CellValue::Empty, |c| c.value.clone());
                source.set(sheet, at, value);
                if let Some(old) = old.filter(|old| has_content(old))
                    && cell.as_ref() != Some(old)
                {
                    overwritten.push(json!({
                        "cell": cell_name(at),
                        "old": match &old.formula {
                            Some(f) => json!(format!("={f}")),
                            None => value_json(&old.value, OUTLINE_TEXT_CHARS),
                        },
                    }));
                }
                last_row = last_row.max(at.row);
                last_col = last_col.max(at.col);
                ops.push(SheetOp::SetCell { sheet, at, cell });
            }
        }
        if ops.is_empty() {
            return Err("Nothing to set: rows held no values.".to_owned());
        }
        let block = Range {
            sheet,
            first: start.first,
            last: CellRef {
                row: last_row,
                col: last_col,
            },
        };
        let cells = ops.len();
        let label = format!("Set {}", range_name(&self.scratch, &block));
        let id = self.propose(label.clone(), ops)?;
        let mut details = json!({"cells": cells});
        if !formulas.is_empty() {
            details["formulas"] = Value::Array(formulas);
        }
        if !overwritten.is_empty() {
            details["overwrites"] = Value::Array(overwritten);
        }
        Ok(self.proposed(id, &label, details))
    }

    fn clear_range(&mut self, args: RangeArgs) -> Result<Value, String> {
        let range = parse_range(&args.range, &self.scratch, self.default_sheet)?;
        let sheet = &self.scratch.sheets[range.sheet];
        let mut ops = Vec::new();
        for (at, cell) in cells_in(sheet, &range).filter(|(_, c)| has_content(c)) {
            if ops.len() as u64 >= MAX_EDIT_CELLS {
                return Err(format!(
                    "More than {MAX_EDIT_CELLS} cells hold content in this range. Clear it in smaller parts."
                ));
            }
            let cell = (cell.style != StyleId::default()).then(|| Cell {
                style: cell.style,
                ..Cell::default()
            });
            ops.push(SheetOp::SetCell {
                sheet: range.sheet,
                at,
                cell,
            });
        }
        let name = range_name(&self.scratch, &range);
        if ops.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": format!("{name} has no content to clear, so no suggestion was made."),
            }));
        }
        let cells = ops.len();
        let label = format!("Clear {name}");
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(
            id,
            &label,
            json!({"cells_cleared": cells, "formatting": "kept"}),
        ))
    }

    fn format_range(&mut self, args: FormatArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let mut range = parse_range(&args.range, wb, self.default_sheet)?;
        let change = StyleChange::from_args(&args)?;
        // Whole rows or columns are limited to the part in use.
        let whole_cols = range.first.row == 0 && range.last.row == MAX_ROWS - 1;
        let whole_rows = range.first.col == 0 && range.last.col == MAX_COLS - 1;
        if whole_cols || whole_rows {
            let extent = used_extent(&wb.sheets[range.sheet])
                .ok_or("The sheet is empty; give an explicit range such as A1:D1.")?;
            if whole_cols {
                range.last.row = extent.1.row;
            }
            if whole_rows {
                range.last.col = extent.1.col;
            }
        }
        if range.cell_count() > MAX_EDIT_CELLS {
            return Err(format!(
                "The range has {} cells; one call may format at most {MAX_EDIT_CELLS}. Use a smaller range.",
                range.cell_count()
            ));
        }
        let cells = &wb.sheets[range.sheet].cells;
        let mut styles: Vec<Style> = wb.styles.clone();
        if styles.is_empty() {
            // Style 0 would have to be added while cells already use it, and
            // the model cannot undo that.
            return Err(
                "This workbook has no style table, so formatting cannot be proposed.".to_owned(),
            );
        }
        let mut ops = Vec::new();
        let mut set = Vec::new();
        for row in range.first.row..=range.last.row {
            for col in range.first.col..=range.last.col {
                let at = CellRef { row, col };
                let old = cells.get(&at).map_or(StyleId::default(), |c| c.style);
                let base = styles.get(old.0 as usize).cloned().unwrap_or_default();
                let new = change.apply(base);
                let id = match styles.iter().position(|s| *s == new) {
                    Some(i) => i,
                    None => {
                        styles.push(new.clone());
                        ops.push(SheetOp::AddStyle(new));
                        styles.len() - 1
                    }
                };
                let id = StyleId(u32::try_from(id).map_err(|_| "Too many styles.")?);
                if id != old {
                    set.push(SheetOp::SetStyle {
                        sheet: range.sheet,
                        at,
                        style: id,
                    });
                }
            }
        }
        let name = range_name(wb, &range);
        if set.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": format!("{name} already has this formatting, so no suggestion was made."),
            }));
        }
        let cells_changed = set.len();
        ops.extend(set);
        let label = format!("Format {name}");
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(
            id,
            &label,
            json!({"cells": cells_changed, "format": change.describe()}),
        ))
    }

    fn rows(&mut self, args: RowsArgs, insert: bool) -> Result<Value, String> {
        let sheet = sheet_arg(&self.scratch, args.sheet.as_deref(), self.default_sheet)?;
        if !(1..=MAX_ROWS).contains(&args.row) {
            return Err(format!("row must be between 1 and {MAX_ROWS}."));
        }
        let count = band_count(args.count)?;
        let at = args.row - 1;
        let last = u64::from(at) + u64::from(count);
        let what = if count == 1 {
            format!("row {}", args.row)
        } else {
            format!("rows {} to {last}", args.row)
        };
        self.band(sheet, Axis::Rows, at, count, insert, what)
    }

    fn columns(&mut self, args: ColumnsArgs, insert: bool) -> Result<Value, String> {
        let sheet = sheet_arg(&self.scratch, args.sheet.as_deref(), self.default_sheet)?;
        let at = parse_column(args.column.trim().trim_start_matches('$')).ok_or_else(|| {
            format!(
                "'{}' is not a column. Give letters such as C or AB.",
                args.column
            )
        })?;
        let count = band_count(args.count)?;
        let what = if count == 1 {
            format!("column {}", column_name(at))
        } else {
            format!(
                "columns {} to {}",
                column_name(at),
                column_name(at.saturating_add(count - 1))
            )
        };
        self.band(sheet, Axis::Cols, at, count, insert, what)
    }

    fn band(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
        insert: bool,
        what: String,
    ) -> Result<Value, String> {
        let sheet_name = quote_sheet(&self.scratch.sheets[sheet].name);
        let (op, label, details) = if insert {
            (
                SheetOp::insert(sheet, axis, at, count),
                format!("Insert {what} on {sheet_name}"),
                json!({"note": "Cells from there on move down or right, and formulas are adjusted."}),
            )
        } else {
            let end = at.saturating_add(count);
            let removed = self.scratch.sheets[sheet]
                .cells
                .iter()
                .filter(|(p, c)| {
                    let v = match axis {
                        Axis::Rows => p.row,
                        Axis::Cols => p.col,
                    };
                    (at..end).contains(&v) && has_content(c)
                })
                .count();
            (
                SheetOp::delete(sheet, axis, at, count),
                format!("Delete {what} on {sheet_name}"),
                json!({
                    "cells_removed": removed,
                    "note": "Formulas that referred to deleted cells will show #REF!.",
                }),
            )
        };
        let id = self.propose(label.clone(), vec![op.rewriting(rewrite_formula)])?;
        Ok(self.proposed(id, &label, details))
    }

    fn add_sheet(&mut self, args: AddSheetArgs) -> Result<Value, String> {
        let name = args.name.trim().to_owned();
        let len = self.scratch.sheets.len();
        let index = match args.position {
            None => len,
            Some(p) if (1..=len as u64 + 1).contains(&p) => (p - 1) as usize,
            Some(_) => {
                return Err(format!("position must be between 1 and {}.", len + 1));
            }
        };
        let label = format!("Add sheet {}", quote_sheet(&name));
        let id = self.propose(label.clone(), vec![SheetOp::add_sheet(index, name)])?;
        Ok(self.proposed(id, &label, json!({"position": index + 1})))
    }

    fn rename_sheet(&mut self, args: RenameSheetArgs) -> Result<Value, String> {
        let index = sheet_arg(&self.scratch, Some(&args.sheet), self.default_sheet)?;
        let new = args.new_name.trim().to_owned();
        let label = format!(
            "Rename sheet {} to {}",
            quote_sheet(&self.scratch.sheets[index].name),
            quote_sheet(&new)
        );
        let op = SheetOp::rename_sheet(index, new).rewriting(rewrite_formula);
        let id = self.propose(label.clone(), vec![op])?;
        Ok(self.proposed(
            id,
            &label,
            json!({"note": "Formulas that refer to the sheet are updated."}),
        ))
    }
}

impl ToolExecutor for Tools<'_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self.call(&call.function.name, &call.function.arguments)
            .map(|value| value.to_string())
    }
}

fn describe(error: &SheetError) -> String {
    match error {
        SheetError::NoSheet(_) => "That sheet does not exist.".to_owned(),
        SheetError::CellOutOfRange(at) => format!("Cell {} is outside the sheet.", cell_name(*at)),
        SheetError::RangeOutOfRange { .. } => {
            "Those rows or columns do not fit in the sheet.".to_owned()
        }
        SheetError::PushedOff => {
            "Inserting there would push cells off the end of the sheet.".to_owned()
        }
        SheetError::BadSheetName { name, reason } => format!("The sheet name '{name}' {reason}."),
        SheetError::DuplicateSheetName(name) => format!("A sheet named '{name}' already exists."),
        other => other.to_string(),
    }
}

fn band_count(count: Option<u32>) -> Result<u32, String> {
    let count = count.unwrap_or(1);
    if (1..=MAX_BAND).contains(&count) {
        Ok(count)
    } else {
        Err(format!("count must be between 1 and {MAX_BAND}."))
    }
}

fn offset(start: CellRef, r: usize, c: usize) -> Option<CellRef> {
    let row = u32::try_from(r).ok()?.checked_add(start.row)?;
    let col = u32::try_from(c).ok()?.checked_add(start.col)?;
    (row < MAX_ROWS && col < MAX_COLS).then_some(CellRef { row, col })
}

pub(crate) fn has_content(cell: &Cell) -> bool {
    cell.formula.is_some() || cell.value != CellValue::Empty
}

/// First and last cell of the content of a sheet.
pub(crate) fn used_extent(sheet: &Sheet) -> Option<(CellRef, CellRef)> {
    sheet
        .cells
        .iter()
        .filter(|(_, c)| has_content(c))
        .fold(None, |acc, (p, _)| {
            Some(match acc {
                None => (*p, *p),
                Some((a, b)) => (
                    CellRef {
                        row: a.row.min(p.row),
                        col: a.col.min(p.col),
                    },
                    CellRef {
                        row: b.row.max(p.row),
                        col: b.col.max(p.col),
                    },
                ),
            })
        })
}

fn clip(range: &Range, (first, last): (CellRef, CellRef)) -> Option<Range> {
    let clipped = Range {
        first: CellRef {
            row: range.first.row.max(first.row),
            col: range.first.col.max(first.col),
        },
        last: CellRef {
            row: range.last.row.min(last.row),
            col: range.last.col.min(last.col),
        },
        ..*range
    };
    (clipped.first.row <= clipped.last.row && clipped.first.col <= clipped.last.col)
        .then_some(clipped)
}

/// Cells of `sheet` inside `range`, row by row.
fn cells_in<'s>(sheet: &'s Sheet, range: &Range) -> impl Iterator<Item = (CellRef, &'s Cell)> {
    let range = *range;
    let from = CellRef {
        row: range.first.row,
        col: 0,
    };
    let to = CellRef {
        row: range.last.row,
        col: u32::MAX,
    };
    sheet
        .cells
        .range(from..=to)
        .filter(move |(p, _)| range.contains(**p))
        .map(|(p, c)| (*p, c))
}

/// A cell value as JSON: numbers, text, true/false, null when empty, and
/// errors as `{"error": "#DIV/0!"}`.
pub(crate) fn value_json(value: &CellValue, max_chars: usize) -> Value {
    match value {
        CellValue::Empty => Value::Null,
        // Whole numbers as integers, so 120 does not read as 120.0.
        CellValue::Number(n) if n.fract() == 0.0 && n.abs() < 9e15 => json!(*n as i64),
        CellValue::Number(n) => serde_json::Number::from_f64(*n)
            .map_or_else(|| json!(number_to_text(*n)), Value::Number),
        CellValue::Text(text) => json!(shorten(text, max_chars)),
        CellValue::Bool(b) => json!(b),
        CellValue::Error(e) => json!({ "error": e }),
    }
}

fn shorten(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!(
            "{}… ({} characters in all)",
            &text[..cut],
            text.chars().count()
        ),
        None => text.to_owned(),
    }
}

enum Input {
    Clear,
    Value(CellValue),
    Formula(String),
}

/// `None` leaves the cell as it is.
fn read_input(value: &Value) -> Result<Option<Input>, String> {
    Ok(Some(match value {
        Value::Null => return Ok(None),
        Value::Bool(b) => Input::Value(CellValue::Bool(*b)),
        Value::Number(n) => match n.as_f64().filter(|n| n.is_finite()) {
            Some(n) => Input::Value(CellValue::Number(n)),
            None => return Err("the number is out of range.".to_owned()),
        },
        Value::String(text) if text.is_empty() => Input::Clear,
        Value::String(text) => match (text.strip_prefix('='), text.strip_prefix('\'')) {
            (Some(_), _) => Input::Formula(text.clone()),
            (None, Some(rest)) => Input::Value(CellValue::Text(rest.to_owned())),
            (None, None) => Input::Value(CellValue::Text(text.clone())),
        },
        _ => {
            return Err(
                "a value must be a number, text, true, false or null, not a list or object."
                    .to_owned(),
            );
        }
    }))
}

enum Query {
    Number(f64),
    Text(String),
}

impl Query {
    fn matches(&self, cell: &Cell, args: &FindArgs) -> bool {
        match self {
            Query::Number(q) => match cell.value {
                CellValue::Number(n) => (n - q).abs() <= 1e-9 * q.abs().max(1.0),
                _ => false,
            },
            Query::Text(q) => {
                let text = match &cell.value {
                    CellValue::Text(t) => t.clone(),
                    CellValue::Number(n) => number_to_text(*n),
                    CellValue::Bool(b) => (if *b { "TRUE" } else { "FALSE" }).to_owned(),
                    CellValue::Error(e) => e.clone(),
                    CellValue::Empty => String::new(),
                };
                let formula = cell.formula.as_ref().map(|f| format!("={f}"));
                let hit = |s: &str| {
                    let s = if args.match_case {
                        s.to_owned()
                    } else {
                        s.to_lowercase()
                    };
                    if args.whole_cell {
                        s == *q
                    } else {
                        s.contains(q.as_str())
                    }
                };
                hit(&text) || formula.as_deref().is_some_and(hit)
            }
        }
    }
}

struct StyleChange {
    number_format: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    font_color: Option<Option<u32>>,
    fill_color: Option<Option<u32>>,
}

impl StyleChange {
    fn from_args(args: &FormatArgs) -> Result<Self, String> {
        let number_format = match &args.number_format {
            Some(f) if f.chars().count() > MAX_NUMBER_FORMAT => {
                return Err("number_format is too long.".to_owned());
            }
            Some(f) if f.trim().eq_ignore_ascii_case("general") => Some(String::new()),
            other => other.clone(),
        };
        let change = Self {
            number_format,
            bold: args.bold,
            italic: args.italic,
            font_color: args.font_color.as_deref().map(parse_color).transpose()?,
            fill_color: args.fill_color.as_deref().map(parse_color).transpose()?,
        };
        if change.number_format.is_none()
            && change.bold.is_none()
            && change.italic.is_none()
            && change.font_color.is_none()
            && change.fill_color.is_none()
        {
            return Err(
                "Give at least one of number_format, bold, italic, font_color or fill_color."
                    .to_owned(),
            );
        }
        Ok(change)
    }

    fn apply(&self, mut style: Style) -> Style {
        if let Some(f) = &self.number_format {
            style.number_format.clone_from(f);
        }
        if let Some(b) = self.bold {
            style.bold = b;
        }
        if let Some(i) = self.italic {
            style.italic = i;
        }
        if let Some(c) = self.font_color {
            style.font_color = c;
        }
        if let Some(c) = self.fill_color {
            style.fill_color = c;
        }
        style
    }

    fn describe(&self) -> Value {
        let color = |c: Option<u32>| c.map_or_else(|| "none".to_owned(), |c| format!("#{c:06X}"));
        let mut out = Map::new();
        if let Some(f) = &self.number_format {
            let f = if f.is_empty() { "General" } else { f };
            out.insert("number_format".into(), json!(f));
        }
        if let Some(b) = self.bold {
            out.insert("bold".into(), json!(b));
        }
        if let Some(i) = self.italic {
            out.insert("italic".into(), json!(i));
        }
        if let Some(c) = self.font_color {
            out.insert("font_color".into(), json!(color(c)));
        }
        if let Some(c) = self.fill_color {
            out.insert("fill_color".into(), json!(color(c)));
        }
        Value::Object(out)
    }
}

/// `#RRGGBB`, or `none` to remove the colour.
pub(crate) fn parse_color(text: &str) -> Result<Option<u32>, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        u32::from_str_radix(hex, 16)
            .map(Some)
            .map_err(|e| e.to_string())
    } else {
        Err(format!(
            "'{text}' is not a colour. Use #RRGGBB, such as #FF0000 for red, or none."
        ))
    }
}

// ---------------------------------------------------------------------------
// Arguments and schemas

pub(crate) fn parse_args<T: DeserializeOwned>(tool: &str, args: Value) -> Result<T, String> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| format!("Bad arguments for {tool}: {e}."))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoArgs {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Content {
    Values,
    Formulas,
    #[default]
    Both,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRangeArgs {
    range: String,
    #[serde(default)]
    content: Content,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindArgs {
    query: Value,
    #[serde(default)]
    sheet: Option<String>,
    #[serde(default)]
    match_case: bool,
    #[serde(default)]
    whole_cell: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetCellsArgs {
    start: String,
    rows: Vec<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RangeArgs {
    range: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatArgs {
    range: String,
    #[serde(default)]
    number_format: Option<String>,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(default)]
    font_color: Option<String>,
    #[serde(default)]
    fill_color: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowsArgs {
    #[serde(default)]
    sheet: Option<String>,
    row: u32,
    #[serde(default)]
    count: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnsArgs {
    #[serde(default)]
    sheet: Option<String>,
    column: String,
    #[serde(default)]
    count: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSheetArgs {
    name: String,
    #[serde(default)]
    position: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameSheetArgs {
    sheet: String,
    new_name: String,
}

pub const TOOL_NAMES: [&str; 12] = [
    "get_outline",
    "read_range",
    "find",
    "set_cells",
    "clear_range",
    "format_range",
    "insert_rows",
    "delete_rows",
    "insert_columns",
    "delete_columns",
    "add_sheet",
    "rename_sheet",
];

pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

trait MinProperties {
    fn with_min_properties(self, n: usize) -> Self;
}

impl MinProperties for Value {
    fn with_min_properties(mut self, n: usize) -> Self {
        self["minProperties"] = json!(n);
        self
    }
}

const ADDRESS: &str = "A1-style address, optionally with a sheet name: B2, A1:C10, C:D, 3:5, Sheet1!A1:B4, 'My Sheet'!B2. Without a sheet name, the active sheet.";

/// The tool definitions sent with every request.
pub fn definitions() -> Vec<ToolDefinition> {
    let range = json!({"type": "string", "description": ADDRESS});
    let sheet = json!({"type": "string", "description": "Sheet name. Default: the active sheet."});
    let count = json!({"type": "integer", "minimum": 1, "maximum": MAX_BAND, "description": "How many. Default 1."});
    let edit = " Only proposes the change: the user reviews it and accepts or rejects it.";
    vec![
        ToolDefinition::function(
            "get_outline",
            "Outline of the workbook: sheets, used ranges, header rows, a few sample rows and counts.",
            object(json!({}), &[]),
        ),
        ToolDefinition::function(
            "read_range",
            format!("Read the non-empty cells of a range, row by row. Returns at most {MAX_READ_CELLS} cells and says how to read the rest."),
            object(
                json!({
                    "range": range,
                    "content": {"type": "string", "enum": ["values", "formulas", "both"], "description": "values: shown values; formulas: formula text where there is one; both (default): values, formulas and formatting."},
                }),
                &["range"],
            ),
        ),
        ToolDefinition::function(
            "find",
            format!("Find cells whose text, number or formula matches. Returns at most {MAX_FIND_RESULTS} matches."),
            object(
                json!({
                    "query": {"type": ["string", "number"], "description": "Text to look for, or a number to match exactly."},
                    "sheet": {"type": "string", "description": "Only search this sheet. Default: all sheets."},
                    "match_case": {"type": "boolean", "description": "Default false."},
                    "whole_cell": {"type": "boolean", "description": "Match the whole cell, not part of it. Default false."},
                }),
                &["query"],
            ),
        ),
        ToolDefinition::function(
            "set_cells",
            format!("Set a block of cells, row by row, from a start cell. At most {MAX_SET_CELLS} cells per call.{edit}"),
            object(
                json!({
                    "start": {"type": "string", "description": "Top-left cell, such as B2 or Budget!A1."},
                    "rows": {
                        "type": "array",
                        "description": "Rows of values. Numbers as JSON numbers; text as strings; formulas as strings starting with =, such as =SUM(B2:B9); true or false; null leaves a cell as it is; \"\" empties it. Start text with ' to keep a leading =.",
                        "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}},
                    },
                }),
                &["start", "rows"],
            ),
        ),
        ToolDefinition::function(
            "clear_range",
            format!("Empty the cells of a range. Formatting stays.{edit}"),
            object(json!({"range": range}), &["range"]),
        ),
        ToolDefinition::function(
            "format_range",
            format!("Set number format, bold, italic or colours of a range. Give only what should change.{edit}"),
            object(
                json!({
                    "range": range,
                    "number_format": {"type": "string", "description": "Excel number format, such as 0.00, #,##0, 0%, yyyy-mm-dd, or General."},
                    "bold": {"type": "boolean"},
                    "italic": {"type": "boolean"},
                    "font_color": {"type": "string", "description": "#RRGGBB, or none to remove."},
                    "fill_color": {"type": "string", "description": "#RRGGBB, or none to remove."},
                }),
                &["range"],
            )
            .with_min_properties(2),
        ),
        ToolDefinition::function(
            "insert_rows",
            format!("Insert empty rows before a row; rows below move down and formulas adjust.{edit}"),
            object(
                json!({"sheet": sheet, "row": {"type": "integer", "minimum": 1, "description": "Row number the new rows start at."}, "count": count}),
                &["row"],
            ),
        ),
        ToolDefinition::function(
            "delete_rows",
            format!("Delete rows; rows below move up.{edit}"),
            object(
                json!({"sheet": sheet, "row": {"type": "integer", "minimum": 1, "description": "First row number to delete."}, "count": count}),
                &["row"],
            ),
        ),
        ToolDefinition::function(
            "insert_columns",
            format!("Insert empty columns before a column; columns to the right move right and formulas adjust.{edit}"),
            object(
                json!({"sheet": sheet, "column": {"type": "string", "description": "Column letters the new columns start at, such as C."}, "count": count}),
                &["column"],
            ),
        ),
        ToolDefinition::function(
            "delete_columns",
            format!("Delete columns; columns to the right move left.{edit}"),
            object(
                json!({"sheet": sheet, "column": {"type": "string", "description": "First column to delete, such as C."}, "count": count}),
                &["column"],
            ),
        ),
        ToolDefinition::function(
            "add_sheet",
            format!("Add an empty sheet.{edit}"),
            object(
                json!({
                    "name": {"type": "string", "description": "Up to 31 characters, without : \\ / ? * [ ]."},
                    "position": {"type": "integer", "minimum": 1, "description": "1 for first. Default: after the last sheet."},
                }),
                &["name"],
            ),
        ),
        ToolDefinition::function(
            "rename_sheet",
            format!("Rename a sheet; formulas that refer to it are updated.{edit}"),
            object(
                json!({"sheet": {"type": "string", "description": "Current sheet name."}, "new_name": {"type": "string"}}),
                &["sheet", "new_name"],
            ),
        ),
    ]
}
