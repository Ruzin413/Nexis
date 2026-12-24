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

mod arrange;
pub(crate) mod chart;
mod design;
mod errors;
mod rules;

use std::collections::{BTreeMap, BTreeSet};

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_formula::date::serial_from_ymd;
use ed_formula::{DateTime, column_name, number_to_text, parse_column, parse_number};
use ed_model::history::Document;
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, StyleId, Workbook};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS, SheetError, SheetOp};
use ed_model::suggest::{SuggestError, SuggestionId, Suggestions};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::address::{
    Range, area_name, cell_name, parse_cell, parse_place, parse_range, quote_sheet, range_name,
    sheet_arg,
};
use crate::args::{Call, tool_name};
use crate::cell_format::{
    FormatArgs, StyleChange, Styler, WidthArgs, format_schema, style_json, width_ops, widths_json,
    widths_schema,
};
use crate::content::{around_json, workbook_json};
use crate::files::TAKE_LAYOUT;
use crate::formula::{Source, check_formula, rewrite_formula};
use crate::names::cell_title;
use crate::prompt::FileView;
use crate::recalc::{Place, Settled, settle};

pub use design::{
    ColumnMatch, DashPart, Dashboard, MakePivot, MakeTable, PartKind, PivotValueOf, PrintArgs,
    ScenarioOf, SheetHands, SheetLayout, SheetLooks, SheetMatch, SheetSeen, SheetTask, SheetWorked,
    TotalOf,
};

/// Most results of formulas in one answer.
const MAX_TOLD: usize = 30;
/// Replaced cells whose headings are told.
const MAX_NAMED: usize = 30;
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
    /// The functions of the app, and whether the model sees pictures.
    hands: Option<&'a mut dyn SheetHands>,
    /// How many files the user gave.
    files: usize,
    sees: bool,
    looks: usize,
    /// The tools for more than cells were sent, and whether they should.
    design: bool,
    design_wanted: bool,
    /// Pictures for the answer to the call that made them.
    pictures: Vec<Vec<u8>>,
    /// Where the last table, dashboard or the like stands.
    made: Option<Range>,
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
            hands: None,
            files: 0,
            sees: false,
            looks: 0,
            design: false,
            design_wanted: false,
            pictures: Vec::new(),
            made: None,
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
        if self.hands.is_some() && tool_name(name, &[design::MORE]) == design::MORE {
            self.design_wanted = true;
            return Ok(json!({"note": "The tools are there now."}));
        }
        if self.has_files() && tool_name(name, &[TAKE_LAYOUT]) == TAKE_LAYOUT {
            let known = vec![self.layout_definition()];
            let call = Call::read(name, arguments, &[TAKE_LAYOUT], known)?;
            return self.take_layout(call.args()?);
        }
        if let Some(hands) = &self.hands
            && design::DESIGN_TOOLS.contains(&tool_name(name, &design::DESIGN_TOOLS))
        {
            let known = design::definitions(&hands.looks());
            let call = Call::read(name, arguments, &design::DESIGN_TOOLS, known)?;
            return self.design_call(call);
        }
        let call = Call::read(name, arguments, &TOOL_NAMES, definitions())?;
        match call.name {
            "get_outline" => {
                let _: NoArgs = call.args()?;
                Ok(self.outline(5))
            }
            "read_range" => self.read_range(call.args()?),
            "find" => self.find(call.args()?),
            "set_cells" => self.set_cells(call.args()?),
            "clear_range" => self.clear_range(call.args()?),
            "format_range" => self.format_range(call.args()?),
            "insert_rows" => self.rows(call.args()?, true),
            "delete_rows" => self.rows(call.args()?, false),
            "insert_columns" => self.columns(call.args()?, true),
            "delete_columns" => self.columns(call.args()?, false),
            "add_sheet" => self.add_sheet(call.args()?),
            "rename_sheet" => self.rename_sheet(call.args()?),
            "fill_formulas" => self.fill_formulas(call.args()?),
            "sort_range" => self.sort_range(call.args()?),
            "filter_range" => self.filter_range(call.args()?),
            "arrange_sheet" => self.arrange_sheet(call.args()?),
            "define_names" => self.define_names(call.args()?),
            "conditional_format" => self.conditional_format(call.args()?),
            "validate_cells" => self.validate_cells(call.args()?),
            "explain_errors" => self.explain_errors(call.args()?),
            "insert_charts" => self.insert_charts(call.args()?),
            _ => Err(call.unknown(&TOOL_NAMES)),
        }
    }

    // -----------------------------------------------------------------------
    // Reading

    /// What the model is shown first: a small workbook whole, of a larger one
    /// the outline and the cells around the selection.
    pub(crate) fn first_view(&self, selected: Option<&Range>) -> FileView {
        if let Some(all) = workbook_json(&self.scratch, self.default_sheet) {
            return FileView::Whole(all);
        }
        let mut outline = self.outline(3);
        if let Some(near) = selected.and_then(|s| around_json(&self.scratch, s)) {
            outline["cells_near_selection"] = near;
        }
        FileView::Outline(outline)
    }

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
        let charts = chart::charts_json(sheet);
        if !charts.is_empty() {
            out.insert("charts".into(), json!(charts));
        }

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
        let range = parse_place(&args.range, wb, self.default_sheet)?;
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
            && let Some(format) =
                (self.scratch.styles.get(cell.style.0 as usize)).and_then(style_json)
        {
            out.insert("format".into(), format);
        }
        if self.marks.cell(sheet, at) {
            out.insert("proposed".into(), json!(true));
        }
        Value::Object(out)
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
        let mut replaced = Vec::new();
        let mut places = Vec::new();
        let mut looks_like_number = Vec::new();
        let mut dates = Vec::new();
        let (mut last_row, mut last_col) = (start.first.row, start.first.col);
        for (r, row) in args.rows.iter().enumerate() {
            for (c, input) in row.iter().enumerate() {
                let at = offset(start.first, r, c).ok_or_else(|| {
                    "The block runs past the last row or column of the sheet.".to_owned()
                })?;
                let place = || format!("Cell {}: ", cell_name(at));
                let Some(input) = read_input(input, wb.date1904).map_err(|e| place() + &e)? else {
                    continue;
                };
                let old = wb.sheets[sheet].cells.get(&at);
                let style = wb.sheets[sheet].style_at(at);
                let input = match (input, wb.styles.get(style.0 as usize)) {
                    // Text stays text where the cell is formatted for it.
                    (Input::Date(_, serial), Some(look)) if look.number_format != "@" => {
                        if matches!(look.number_format.as_str(), "" | "General") {
                            dates.push(at);
                        }
                        Input::Value(CellValue::Number(serial))
                    }
                    (Input::Date(text, _), _) => Input::Value(CellValue::Text(text)),
                    (other, _) => other,
                };
                if let Input::Value(CellValue::Text(t)) = &input
                    && like_a_number(t)
                {
                    looks_like_number.push(cell_name(at));
                }
                let cell = match input {
                    Input::Date(..) => continue,
                    Input::Clear if old.is_none() || style == StyleId::default() => None,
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
                        formulas.push(((sheet, at), formula.clone()));
                        Some(Cell {
                            value: CellValue::Empty,
                            formula: Some(formula),
                            style,
                            ..Cell::default()
                        })
                    }
                };
                let value = cell.as_ref().map_or(CellValue::Empty, |c| c.value.clone());
                source.set(sheet, at, value);
                places.push((sheet, at));
                if let Some(old) = old.filter(|old| has_content(old))
                    && cell.as_ref() != Some(old)
                {
                    replaced.push(at);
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
        let settled = settle(&mut source, wb, &formulas, &places, self.now);
        let mut values = Vec::new();
        for op in &mut ops {
            if let SheetOp::SetCell { at, cell, .. } = op {
                let value = source.shown((sheet, *at));
                if let Some(cell) = cell.as_mut().filter(|c| c.formula.is_some()) {
                    cell.value = value.clone();
                }
                values.push((*at, value));
            }
        }
        let results = formula_results(&source, &formulas);
        let cells = ops.len();
        if !args.formats.is_empty() || !dates.is_empty() {
            let mut styler = Styler::new(wb)?;
            let date = StyleChange::number_format("yyyy-mm-dd");
            for at in dates {
                let cell = Range {
                    sheet,
                    first: at,
                    last: at,
                };
                styler.format(cell, &date)?;
            }
            for format in &args.formats {
                let range = parse_range(&format.range, wb, sheet)?;
                styler.format(range, &StyleChange::from_args(format)?)?;
            }
            ops.extend(styler.finish().0);
        }
        let widths = width_ops(wb, sheet, &args.column_widths, &values)?;
        let block = Range {
            sheet,
            first: start.first,
            last: CellRef {
                row: last_row,
                col: last_col,
            },
        };
        let label = format!("Set {}", range_name(&self.scratch, &block));
        let mut details = json!({"cells": cells});
        if !widths.is_empty() {
            details["column_widths"] = widths_json(&widths);
            ops.extend(widths);
        }
        let id = self.propose(label.clone(), ops)?;
        if !looks_like_number.is_empty() {
            looks_like_number.truncate(20);
            details["kept_as_text"] = json!(format!(
                "{} hold text that looks like a number or date, so formulas do not count it. If it should count, set it again as a JSON number, or a date as YYYY-MM-DD.",
                looks_like_number.join(", ")
            ));
        }
        add_results(&mut details, results);
        add_settled(&mut details, &self.scratch, &settled);
        if !overwritten.is_empty() {
            // By their headings: a value in the wrong cell is seen at once.
            for (old, at) in overwritten.iter_mut().zip(replaced).take(MAX_NAMED) {
                if let Some(name) = cell_title(&self.scratch, sheet, at) {
                    old["is"] = json!(name);
                }
            }
            details["check"] = json!(
                "Are these the cells you meant? If not, set them back and set the right ones."
            );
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

    fn format_range(&mut self, args: FormatRangesArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        if args.formats.is_empty() && args.column_widths.is_empty() {
            return Err("formats is empty. Give at least one range with its format.".to_owned());
        }
        let mut styler = Styler::new(wb)?;
        let mut names = Vec::new();
        let mut looks = Vec::new();
        for format in &args.formats {
            let change = StyleChange::from_args(format)?;
            let range = parse_range(&format.range, wb, self.default_sheet)?;
            let range = styler.format(range, &change)?;
            let name = range_name(wb, &range);
            looks.push(json!({"range": name, "format": change.describe()}));
            names.push(name);
        }
        let (mut ops, cells) = styler.finish();
        let widths = width_ops(wb, self.default_sheet, &args.column_widths, &[])?;
        if ops.is_empty() && widths.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": "Everything already looks so, so no suggestion was made.",
            }));
        }
        let label = match names.as_slice() {
            [] => "Set column widths".to_owned(),
            [one] => format!("Format {one}"),
            [one, two] => format!("Format {one} and {two}"),
            [one, ..] => format!("Format {one} and {} more ranges", names.len() - 1),
        };
        let mut details = json!({"cells": cells, "formats": looks});
        if !widths.is_empty() {
            details["column_widths"] = widths_json(&widths);
            ops.extend(widths);
        }
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(id, &label, details))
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

    fn pictures(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pictures)
    }

    fn more_tools(&mut self) -> Vec<ToolDefinition> {
        self.send_more()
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

pub(crate) fn clip(range: &Range, (first, last): (CellRef, CellRef)) -> Option<Range> {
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
pub(crate) fn cells_in<'s>(
    sheet: &'s Sheet,
    range: &Range,
) -> impl Iterator<Item = (CellRef, &'s Cell)> {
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
    /// The text of a date, and its day number.
    Date(String, f64),
    Formula(String),
}

/// `None` leaves the cell as it is.
fn read_input(value: &Value, date1904: bool) -> Result<Option<Input>, String> {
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
            (None, None) => match (iso_date(text, date1904), text.parse::<f64>()) {
                (Some(serial), _) => Input::Date(text.clone(), serial),
                // A number in quotes, if it would show the same digits.
                (_, Ok(n)) if n.is_finite() && text.len() <= 11 && number_to_text(n) == *text => {
                    Input::Value(CellValue::Number(n))
                }
                _ => Input::Value(CellValue::Text(text.clone())),
            },
        },
        _ => {
            return Err(
                "a value must be a number, text, true, false or null, not a list or object."
                    .to_owned(),
            );
        }
    }))
}

/// The day number of `2026-12-16`; `None` for anything else.
pub(crate) fn iso_date(text: &str, date1904: bool) -> Option<f64> {
    let form = |(i, b): (usize, u8)| match i {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    };
    if text.len() != 10 || !text.bytes().enumerate().all(form) {
        return None;
    }
    let part = |r: std::ops::Range<usize>| text[r].parse::<u32>().ok();
    let (y, m, d) = (part(0..4)?, part(5..7)?, part(8..10)?);
    serial_from_ymd(i64::from(y), m, d, date1904).map(|n| n as f64)
}

/// Text such as `1,200`, `4.50`, `50%` or `12/16/2026`, which counts for
/// nothing in a formula. Codes such as `0042` are meant as text.
fn like_a_number(text: &str) -> bool {
    let code = text.len() > 1 && text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit());
    let short = text.len() <= 24 && text.contains(|c: char| c.is_ascii_digit());
    short && !code && parse_number(text, false).is_some()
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

// ---------------------------------------------------------------------------
// Arguments and schemas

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
    #[serde(default)]
    formats: Vec<FormatArgs>,
    #[serde(default)]
    column_widths: Vec<WidthArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RangeArgs {
    range: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatRangesArgs {
    formats: Vec<FormatArgs>,
    #[serde(default)]
    column_widths: Vec<WidthArgs>,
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

pub const TOOL_NAMES: [&str; 21] = [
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
    "fill_formulas",
    "sort_range",
    "filter_range",
    "arrange_sheet",
    "define_names",
    "conditional_format",
    "validate_cells",
    "explain_errors",
    "insert_charts",
];

pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

const ADDRESS: &str = "A1-style address, optionally with a sheet name: B2, A1:C10, C:D, 3:5, Sheet1!A1:B4, 'My Sheet'!B2. Without a sheet name, the active sheet.";

/// The tool definitions sent with every request.
pub fn definitions() -> Vec<ToolDefinition> {
    let range = json!({"type": "string", "description": ADDRESS});
    let sheet = json!({"type": "string", "description": "Sheet name. Default: the active sheet."});
    let count = json!({"type": "integer", "minimum": 1, "maximum": MAX_BAND, "description": "How many. Default 1."});
    let formats = json!({"type": "array", "items": format_schema(range.clone())});
    vec![
        ToolDefinition::function(
            "get_outline",
            "Not needed for a file given complete. Outline of the workbook: sheets, used ranges, header rows, a few sample rows and counts.",
            object(json!({}), &[]),
        ),
        ToolDefinition::function(
            "read_range",
            format!(
                "Not needed for a file given complete. Read the non-empty cells of a range, row by row. Returns at most {MAX_READ_CELLS} cells and says how to read the rest."
            ),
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
            format!(
                "Find cells whose text, number or formula matches. Returns at most {MAX_FIND_RESULTS} matches."
            ),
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
            format!(
                "Set a block of cells, row by row, from a start cell, and with it the formats and column widths it needs. At most {MAX_SET_CELLS} cells per call."
            ),
            object(
                json!({
                    "start": {"type": "string", "description": "Top-left cell, such as B2 or Budget!A1."},
                    "rows": {
                        "type": "array",
                        "description": "Rows of values. Numbers as JSON numbers; text as strings; formulas as strings starting with =, such as =SUM(B2:B9); true or false; null leaves a cell as it is; \"\" empties it. A date as YYYY-MM-DD becomes a real date. Start text with ' to keep it as text.",
                        "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}},
                    },
                    "formats": formats,
                    "column_widths": widths_schema(),
                }),
                &["start", "rows"],
            ),
        ),
        ToolDefinition::function(
            "clear_range",
            "Empty the cells of a range. Formatting stays.",
            object(json!({"range": range}), &["range"]),
        ),
        ToolDefinition::function(
            "format_range",
            "Format ranges: number format, font, colors, alignment, wrapping, borders and column widths. Give only what should change, and all ranges in one call.",
            object(
                json!({"formats": formats, "column_widths": widths_schema()}),
                &["formats"],
            ),
        ),
        ToolDefinition::function(
            "insert_rows",
            "Insert empty rows before a row; rows below move down and formulas adjust.",
            object(
                json!({"sheet": sheet, "row": {"type": "integer", "minimum": 1, "description": "Row number the new rows start at."}, "count": count}),
                &["row"],
            ),
        ),
        ToolDefinition::function(
            "delete_rows",
            "Delete rows; rows below move up.",
            object(
                json!({"sheet": sheet, "row": {"type": "integer", "minimum": 1, "description": "First row number to delete."}, "count": count}),
                &["row"],
            ),
        ),
        ToolDefinition::function(
            "insert_columns",
            "Insert empty columns before a column; columns to the right move right and formulas adjust.",
            object(
                json!({"sheet": sheet, "column": {"type": "string", "description": "Column letters the new columns start at, such as C."}, "count": count}),
                &["column"],
            ),
        ),
        ToolDefinition::function(
            "delete_columns",
            "Delete columns; columns to the right move left.",
            object(
                json!({"sheet": sheet, "column": {"type": "string", "description": "First column to delete, such as C."}, "count": count}),
                &["column"],
            ),
        ),
        ToolDefinition::function(
            "add_sheet",
            "Add an empty sheet.",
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
            "Rename a sheet; formulas that refer to it are updated.",
            object(
                json!({"sheet": {"type": "string", "description": "Current sheet name."}, "new_name": {"type": "string"}}),
                &["sheet", "new_name"],
            ),
        ),
        ToolDefinition::function(
            "fill_formulas",
            "Fill ranges with a formula, such as a whole column. Write it for the first cell; addresses move along as when copying, except those with $.",
            object(
                json!({"fills": list(
                    json!({"range": text("Cells to fill, without the header: E2:E120."), "formula": text("Formula for the first cell: =C2*D2.")}),
                    &["range", "formula"],
                )}),
                &["fills"],
            ),
        ),
        ToolDefinition::function(
            "sort_range",
            "Sort the rows of a table; formulas move with their rows.",
            object(
                json!({
                    "range": text("All columns of the table, with the header: A1:F40."),
                    "by": list(
                        json!({"column": text("Column letter or header."), "descending": {"type": "boolean"}}),
                        &["column"],
                    ),
                    "header": {"type": "boolean", "description": "Whether the first row is a header. Default: found out."},
                    "only_these_columns": {"type": "boolean", "description": "Sort even if columns next to the range hold data."},
                }),
                &["range", "by"],
            ),
        ),
        ToolDefinition::function(
            "filter_range",
            "Show only the rows of a table that meet all conditions; the others are hidden, not deleted.",
            object(
                json!({
                    "range": text("The table with its header: A1:F40."),
                    "conditions": list(
                        json!({
                            "column": text("Column letter or header."),
                            "keep": {"type": "string", "enum": ["equal", "not_equal", "greater", "greater_or_equal", "less", "less_or_equal", "between", "contains", "not_contains", "begins", "ends", "top", "bottom", "above_average", "below_average", "blank", "not_blank"]},
                            "value": {"type": ["string", "number", "array"], "description": "Number, text or date as YYYY-MM-DD; for equal also a list; for top and bottom how many."},
                            "value2": {"type": ["string", "number"], "description": "Upper end of between."},
                        }),
                        &["column", "keep"],
                    ),
                    "remove": {"type": "boolean", "description": "Take the filter away and show all rows."},
                }),
                &["range"],
            ),
        ),
        ToolDefinition::function(
            "arrange_sheet",
            "Merge cells, freeze panes, set row heights, hide or show rows and columns.",
            object(
                json!({
                    "sheet": sheet,
                    "merge": texts("Ranges, each to become one cell: A1:F1."),
                    "unmerge": texts("Ranges."),
                    "freeze_rows": {"type": "integer", "minimum": 0, "description": "Rows at the top that stay in view; 0 for none."},
                    "freeze_columns": {"type": "integer", "minimum": 0},
                    "row_heights": list(
                        json!({"rows": text("2 or 2:10."), "height": {"type": ["number", "string"], "description": "In points, or \"auto\"."}}),
                        &["rows", "height"],
                    ),
                    "hide": texts("Rows or columns: 5:8, C:E."),
                    "show": texts("Rows or columns."),
                }),
                &[],
            ),
        ),
        ToolDefinition::function(
            "define_names",
            "Name ranges or values for use in formulas; an existing name gets the new meaning.",
            object(
                json!({"names": list(
                    json!({"name": text("Letters, digits and _, no spaces: Tax_rate."), "refers_to": text("Sheet1!B2:B9, or a value such as =0.13.")}),
                    &["name", "refers_to"],
                )}),
                &["names"],
            ),
        ),
        ToolDefinition::function(
            "conditional_format",
            "Format cells by their values, now and when they change.",
            object(
                json!({
                    "rules": list(
                        json!({
                            "range": range,
                            "when": {"type": "string", "enum": ["equal", "not_equal", "greater", "greater_or_equal", "less", "less_or_equal", "between", "not_between", "contains", "not_contains", "begins", "ends", "duplicate", "unique", "top", "bottom", "top_percent", "bottom_percent", "above_average", "below_average", "blank", "not_blank", "error", "formula", "color_scale", "data_bar", "icons"]},
                            "value": {"type": ["string", "number"], "description": "Number, text, date as YYYY-MM-DD or formula with =. For top and bottom how many. For formula one that is true, written for the first cell: =$C2>100 formats whole rows."},
                            "value2": {"type": ["string", "number"], "description": "Upper end of between."},
                            "fill_color": text("#RRGGBB. Default: dark red on light red."),
                            "font_color": text("#RRGGBB."),
                            "bold": {"type": "boolean"},
                        }),
                        &["range", "when"],
                    ),
                    "clear": texts("Ranges to take conditional formatting from."),
                }),
                &[],
            ),
        ),
        ToolDefinition::function(
            "validate_cells",
            "Limit what may be typed into cells, such as a drop-down list.",
            object(
                json!({"rules": list(
                    json!({
                        "range": range,
                        "allow": {"type": "string", "enum": ["list", "whole", "decimal", "date", "text_length", "formula", "anything"]},
                        "values": {"type": "array", "items": {"type": ["string", "number"]}, "description": "Choices of a list."},
                        "list_range": text("Or the cells that hold the choices."),
                        "min": {"type": ["string", "number"]},
                        "max": {"type": ["string", "number"]},
                        "formula": text("True for what is allowed, written for the first cell."),
                        "message": text("Shown when something else is typed."),
                    }),
                    &["range", "allow"],
                )}),
                &["rules"],
            ),
        ),
        ToolDefinition::function(
            "explain_errors",
            "Why cells show #N/A, #DIV/0!, #VALUE! and the like: the cell the error starts in, the part of its formula that fails, the values and the closest matches of a lookup. Call it before repairing a formula.",
            object(
                json!({"range": {"type": "string", "description": "Default: the whole workbook."}}),
                &[],
            ),
        ),
        ToolDefinition::function(
            "insert_charts",
            "Make charts of cells, or delete charts. They follow the cells when these change.",
            chart::schema(),
        ),
    ]
}

/// What new formulas give, errors first, and how many are not told.
fn formula_results(source: &Source<'_>, formulas: &[(Place, String)]) -> (Vec<Value>, usize) {
    let mut all: Vec<(&(Place, String), CellValue)> =
        formulas.iter().map(|f| (f, source.shown(f.0))).collect();
    if all.len() > MAX_TOLD {
        all.sort_by_key(|(_, value)| !matches!(value, CellValue::Error(_)));
    }
    let more = all.len().saturating_sub(MAX_TOLD);
    let told = all.into_iter().take(MAX_TOLD);
    let told = told.map(|(((_, at), formula), value)| {
        json!({
            "cell": cell_name(*at),
            "formula": format!("={formula}"),
            "value": value_json(&value, OUTLINE_TEXT_CHARS),
        })
    });
    (told.collect(), more)
}

fn add_results(details: &mut Value, (told, more): (Vec<Value>, usize)) {
    if told.is_empty() {
        return;
    }
    if more > 0 {
        let errors = told
            .last()
            .is_some_and(|f| f["value"].as_str().is_some_and(|v| v.starts_with('#')));
        details["more_formulas"] = json!(match errors {
            true => format!("{more} more, which may show errors too"),
            false => format!("{more} more, all without an error"),
        });
    }
    details["formulas"] = Value::Array(told);
}

/// Other cells that will show something else once a proposal is accepted.
fn add_settled(details: &mut Value, wb: &Workbook, settled: &Settled) {
    let name = |(sheet, at): Place| {
        let range = Range {
            sheet,
            first: at,
            last: at,
        };
        range_name(wb, &range)
    };
    if !settled.others.is_empty() {
        let told = settled.others.iter().take(MAX_TOLD);
        let told: Map<String, Value> = told
            .map(|(at, value)| (name(*at), value_json(value, OUTLINE_TEXT_CHARS)))
            .collect();
        details["other_formulas_will_show"] = Value::Object(told);
        if settled.others.len() > MAX_TOLD {
            details["more_other_formulas"] = json!(settled.others.len() - MAX_TOLD);
        }
    }
    if !settled.circular.is_empty() {
        let cells: Vec<String> = settled.circular.iter().take(10).map(|p| name(*p)).collect();
        details["circular"] = json!(format!(
            "{} depend on themselves and show 0. Correct them.",
            cells.join(", ")
        ));
    }
}

fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn texts(description: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": description})
}

fn list(properties: Value, required: &[&str]) -> Value {
    json!({"type": "array", "items": object(properties, required)})
}
