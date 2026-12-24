//! Tables, pivot tables, dashboards, what-if, sparklines and the printed
//! page. The model says what and with which cells; the app does it on a copy
//! with the functions of its ribbon and hands back the operations, which are
//! proposed like any other change.

use ed_ai_client::ToolDefinition;
use ed_formula::number_to_text;
use ed_model::sheet::Workbook;
use ed_model::sheet_ops::SheetOp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Call, Tools, list, object, text, texts, used_extent};
use crate::address::{Range, cell_name, parse_cell, parse_range, range_name, sheet_arg};
use crate::files::take_layout;

/// Looks at a sheet in one request; each is paid for in every round.
const MAX_LOOKS: usize = 4;
/// Parts of one dashboard.
const MAX_PARTS: usize = 16;
const MAX_SCENARIOS: usize = 12;

pub(super) const DESIGN_TOOLS: [&str; 7] = [
    "make_table",
    "pivot_table",
    "dashboard",
    "what_if",
    "sparklines",
    "print_setup",
    "look",
];

/// Asks for the tools above.
pub(super) const MORE: &str = "design_tools";

/// Whether a request is about more than cells.
fn asks_for_design(request: &str) -> bool {
    const SIGNS: [&str; 34] = [
        "design",
        "look",
        "table",
        "pivot",
        "dashboard",
        "overview",
        "summar",
        "report",
        "chart",
        "graph",
        "goal",
        "break even",
        "break-even",
        "what if",
        "scenario",
        "sparkline",
        "trend",
        "print",
        "page",
        "paper",
        "landscape",
        "nice",
        "beautif",
        "professional",
        "total",
        "analy",
        "kpi",
        "डिजाइन",
        "तालिका",
        "ड्यासबोर्ड",
        "सारांश",
        "प्रतिवेदन",
        "छाप",
        "लक्ष्य",
    ];
    let request = request.to_lowercase();
    SIGNS.iter().any(|s| request.contains(s))
}

/// The names the app has for the looks of tables.
#[derive(Clone, Debug, Default)]
pub struct SheetLooks {
    pub tables: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TotalOf {
    pub column: String,
    /// sum, average, count, min, max or none.
    pub calc: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MakeTable {
    pub range: String,
    pub name: Option<String>,
    pub style: Option<String>,
    /// Whether the first row is a header.
    pub header: Option<bool>,
    pub total_row: Option<bool>,
    pub totals: Vec<TotalOf>,
    pub first_column: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PivotValueOf {
    pub column: String,
    pub calc: String,
    pub name: Option<String>,
    /// "total", "row" or "column": as a share of it.
    pub percent_of: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MakePivot {
    pub source: String,
    pub rows: Vec<String>,
    pub columns: Vec<String>,
    pub filters: Vec<String>,
    pub values: Vec<PivotValueOf>,
    /// For columns with dates: year, quarter, month or day.
    pub dates_by: Vec<String>,
    pub largest_first: bool,
    /// Its top left cell; without it a new sheet.
    pub place: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    #[default]
    #[serde(alias = "figure", alias = "kpi", alias = "card")]
    Number,
    Chart,
    Table,
    #[serde(alias = "note")]
    Text,
}

/// One thing on a dashboard.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DashPart {
    pub kind: PartKind,
    pub title: String,
    /// Of a number: a formula that names its sheet or table.
    pub formula: String,
    pub format: Option<String>,
    /// Small words below, or a formula.
    pub note: String,
    /// The records, with the header.
    pub source: String,
    /// Group the records by this column...
    pub by: Option<String>,
    /// ...for dates by year, quarter, month or day...
    pub dates_by: Option<String>,
    /// ...and work out this column with calc.
    pub value: Option<String>,
    pub calc: String,
    pub top: Option<usize>,
    /// Of a chart: column, bar, line, area, pie or doughnut.
    #[serde(rename = "type")]
    pub look: String,
    /// The whole width instead of half.
    pub wide: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dashboard {
    pub name: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub items: Vec<DashPart>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CellSet {
    pub cell: String,
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OneScenario {
    pub name: String,
    pub note: String,
    pub values: Vec<CellSet>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WhatIfKind {
    GoalSeek,
    Scenarios,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WhatIfArgs {
    kind: WhatIfKind,
    /// The cell with the formula that should give `goal`...
    result: Option<String>,
    goal: Option<f64>,
    /// ...by another value in this cell.
    change: Option<String>,
    #[serde(default)]
    scenarios: Vec<OneScenario>,
    #[serde(default)]
    results: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SparksArgs {
    source: String,
    cells: String,
    kind: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintArgs {
    pub sheet: Option<String>,
    pub paper: Option<String>,
    pub landscape: Option<bool>,
    /// normal, narrow or wide.
    pub margins: Option<String>,
    /// So many pages wide and high; 0 as many as it takes.
    pub fit_wide: Option<u16>,
    pub fit_high: Option<u16>,
    /// Only these cells.
    pub area: Option<String>,
    /// Rows of the top repeated on every page: 1 or 1:2.
    pub repeat_rows: Option<String>,
    pub header: Option<String>,
    pub footer: Option<String>,
    pub gridlines: Option<bool>,
}

/// One thing for the app to do on a copy. Places are resolved already.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetTask {
    Table(Range, MakeTable),
    /// With the place of a pivot table on a sheet there is.
    Pivot(Option<Range>, MakePivot),
    /// With the records of each part.
    Dashboard(Dashboard, Vec<Option<Range>>),
    /// The formula, what it should give and the cell to change: nothing is
    /// changed, the answer says the value.
    Goal(Range, f64, Range),
    /// On a sheet; the cells with their new content; the results to compare.
    Scenarios(usize, Vec<ScenarioOf>, Vec<Range>),
    /// The values and the cells for the sparklines.
    Sparks(String, Range, Range),
    Print(usize, PrintArgs, Option<Range>),
    /// The look of a file the user gave.
    Layout(SheetLayout),
}

/// A column here that looks like one there, by their headings.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnMatch {
    pub here: String,
    pub there: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SheetMatch {
    /// A sheet here, and the one there it is to look like.
    pub sheet: String,
    pub like: String,
    pub columns: Vec<ColumnMatch>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SheetLayout {
    /// Its number, from 1.
    pub file: usize,
    pub matches: Vec<SheetMatch>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioOf {
    pub name: String,
    pub note: String,
    pub values: Vec<(Range, String)>,
}

/// What was done.
#[derive(Clone, Debug, Default)]
pub struct SheetWorked {
    pub ops: Vec<SheetOp>,
    /// More for the answer, an object.
    pub about: Value,
    /// Of Goal Seek.
    pub found: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct SheetSeen {
    pub problems: Vec<String>,
    pub picture: Option<Vec<u8>>,
}

/// The app's own functions, working on a copy. Errors are for the model.
pub trait SheetHands {
    fn looks(&self) -> SheetLooks;
    fn work(&mut self, wb: &Workbook, task: &SheetTask) -> Result<SheetWorked, String>;
    fn look(&mut self, wb: &Workbook, part: &Range, picture: bool) -> Result<SheetSeen, String>;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookArgs {
    range: Option<String>,
}

const CALCS: [&str; 5] = ["sum", "average", "count", "min", "max"];

pub(super) fn definitions(looks: &SheetLooks) -> Vec<ToolDefinition> {
    let calc = json!({"type": "string", "enum": CALCS});
    let units = ["year", "quarter", "month", "day"];
    let yes = json!({"type": "boolean"});
    let number = json!({"type": "integer"});
    vec![
        ToolDefinition::function(
            "make_table",
            "Make a real table with a style, filter buttons and a total row, or change one there is. Formulas can use its name: =SUM(Sales[Amount]).",
            object(
                json!({
                    "range": text("With the header: A1:F40."),
                    "name": text("One word, such as Sales."),
                    "style": {"type": "string", "enum": looks.tables},
                    "header": yes,
                    "total_row": yes,
                    "totals": list(json!({"column": text("Header."), "calc": {"type": "string", "enum": ["sum", "average", "count", "min", "max", "none"]}}), &["column", "calc"]),
                    "first_column": yes,
                }),
                &["range"],
            ),
        ),
        ToolDefinition::function(
            "pivot_table",
            "Summarize records in a pivot table, on a new sheet unless place says where. Columns are named by their headers.",
            object(
                json!({
                    "source": text("Name of a table, or the records with their header."),
                    "rows": texts("Headers."), "columns": texts("Headers."), "filters": texts("Headers."),
                    "values": list(json!({"column": text("Header."), "calc": calc, "name": text("Shown for it."),
                        "percent_of": {"type": "string", "enum": ["total", "row", "column"]}}), &["column"]),
                    "dates_by": {"type": "array", "items": {"type": "string", "enum": units}, "description": "How to group dates. Default: year and month."},
                    "largest_first": yes,
                    "place": text("Top left cell."),
                    "name": text("Of the pivot table."),
                }),
                &["source", "values"],
            ),
        ),
        ToolDefinition::function(
            "dashboard",
            "A sheet of its own with large numbers, charts and small tables that stay live. Say what each shows: where it stands, colors and sizes are done for you. A chart or table shows source as it is, or grouped: by a column, with calc of value.",
            object(
                json!({
                    "name": text("Of the sheet. Default: Dashboard."),
                    "title": text("What it is about."), "subtitle": text("Such as the period."),
                    "items": list(json!({
                        "kind": {"type": "string", "enum": ["number", "chart", "table", "text"]},
                        "title": text("What it says."),
                        "formula": text("Of a number, naming the sheet or table: =SUM(Sales[Amount]), =MAX(Data!C2:C90). Instead source, by and value show the name of the largest, such as the best shop."),
                        "format": text("Number format, such as #,##0 or 0%."),
                        "note": text("Small words below a number, or a text."),
                        "source": text("Name of a table, or the records with their header: Data!A1:D90."),
                        "by": text("Header to group by."),
                        "dates_by": {"type": "string", "enum": units},
                        "value": text("Header of the numbers."),
                        "calc": calc,
                        "top": {"type": "integer", "description": "Only so many of the largest."},
                        "type": {"type": "string", "enum": ["column", "bar", "line", "area", "pie", "doughnut"]},
                        "wide": {"type": "boolean", "description": "The whole width instead of half."},
                    }), &["kind", "title"]),
                }),
                &["title", "items"],
            ),
        ),
        ToolDefinition::function(
            "what_if",
            "goal_seek: find the value of the cell change with which the formula in result gives goal. scenarios: keep sets of values for the same cells and compare the results on a new sheet.",
            object(
                json!({
                    "kind": {"type": "string", "enum": ["goal_seek", "scenarios"]},
                    "result": text("Cell with a formula."), "goal": {"type": "number"},
                    "change": text("Cell with a value."),
                    "scenarios": list(json!({"name": text("Such as Good year."), "note": text(""),
                        "values": list(json!({"cell": text("Such as B3."), "value": {"type": ["number", "string"]}}), &["cell", "value"])}), &["name", "values"]),
                    "results": texts("Cells with formulas to compare."),
                }),
                &["kind"],
            ),
        ),
        ToolDefinition::function(
            "sparklines",
            "Small charts inside cells, one for each row or column of numbers.",
            object(
                json!({
                    "source": text("The numbers: B2:M9."),
                    "cells": text("Where they go, one cell for each: N2:N9."),
                    "kind": {"type": "string", "enum": ["line", "column", "win_loss"]},
                }),
                &["source", "cells"],
            ),
        ),
        ToolDefinition::function(
            "print_setup",
            "How a sheet is printed.",
            object(
                json!({
                    "sheet": text("Default: the active sheet."),
                    "paper": {"type": "string", "enum": ["a4", "letter"]},
                    "landscape": yes,
                    "margins": {"type": "string", "enum": ["normal", "narrow", "wide"]},
                    "fit_wide": number, "fit_high": {"type": "integer", "description": "Pages; 0 for as many as it takes."},
                    "area": text("Print only these cells."),
                    "repeat_rows": text("Rows on top of every page: 1:1."),
                    "header": text("In the middle."),
                    "footer": text("In the middle; [page] and [pages] are numbers."),
                    "gridlines": yes,
                }),
                &[],
            ),
        ),
        ToolDefinition::function(
            "look",
            "See part of a sheet with your proposals, and what is wrong there. Default: what you made last.",
            object(json!({"range": text("Or the name of a sheet.")}), &[]),
        ),
    ]
}

impl SheetTask {
    /// What the card says.
    fn label(&self, wb: &Workbook) -> String {
        match self {
            SheetTask::Table(r, t) => match &t.name {
                Some(name) => format!("Make {} the table {name}", range_name(wb, r)),
                None => format!("Make {} a table", range_name(wb, r)),
            },
            SheetTask::Pivot(_, t) => format!("Pivot table of {}", t.source),
            SheetTask::Dashboard(d, _) => format!("Add the dashboard \u{201c}{}\u{201d}", d.title),
            SheetTask::Goal(..) => "Goal Seek".into(),
            SheetTask::Scenarios(_, list, _) => {
                let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
                format!("Compare scenarios: {}", names.join(", "))
            }
            SheetTask::Sparks(_, _, to) => format!("Sparklines in {}", range_name(wb, to)),
            SheetTask::Print(sheet, ..) => {
                let name = wb.sheets.get(*sheet).map_or("", |s| &s.name);
                format!("Set up {name} for printing")
            }
            SheetTask::Layout(_) => "Take over the layout of the other file".into(),
        }
    }
}

/// A part of a dashboard without what it shows.
fn lacks(p: &DashPart) -> Option<&'static str> {
    let calc = !p.source.trim().is_empty() && p.value.is_some();
    match p.kind {
        PartKind::Number if p.formula.trim().is_empty() && !calc => Some(
            r#"A number needs a formula: {"kind": "number", "title": "Sales", "formula": "=SUM(Data!D2:D90)"}."#,
        ),
        PartKind::Chart | PartKind::Table if p.source.trim().is_empty() => Some(
            r#"A chart or table needs its source: {"kind": "chart", "title": "Sales by city", "type": "bar", "source": "Data!A1:D90", "by": "City", "value": "Amount", "calc": "sum"}."#,
        ),
        PartKind::Text if p.note.trim().is_empty() && p.title.trim().is_empty() => {
            Some("A text needs its words in note.")
        }
        _ => None,
    }
}

impl<'a> Tools<'a> {
    /// Lends the functions of the app; `sees` when the model can see
    /// pictures.
    pub fn with_hands(mut self, hands: &'a mut dyn SheetHands, sees: bool) -> Self {
        (self.hands, self.sees) = (Some(hands), sees);
        self
    }

    /// So many files were given for this chat.
    pub fn with_files(mut self, files: usize) -> Self {
        self.files = files;
        self
    }

    pub(crate) fn has_files(&self) -> bool {
        self.files > 0 && self.hands.is_some()
    }

    pub(super) fn layout_definition(&self) -> ToolDefinition {
        let pair = object(
            json!({"here": {"type": "string"}, "there": {"type": "string"}}),
            &["here", "there"],
        );
        let one = object(
            json!({"sheet": {"type": "string"}, "like": {"type": "string"},
                   "columns": {"type": "array", "items": pair}}),
            &["sheet"],
        );
        take_layout(
            self.files,
            "Theme, cell styles, looks of headings, rows and totals, column widths, number formats, frozen rows and print setup come from it; sheets and columns of the same name belong together, else those at the same place.",
            json!({
                "type": "array",
                "description": "Only where names differ: a sheet here, the sheet there it is to look like, and headings that mean the same.",
                "items": one,
            }),
        )
    }

    pub(super) fn take_layout(&mut self, layout: SheetLayout) -> Result<Value, String> {
        if !(1..=self.files).contains(&layout.file) {
            return Err(format!(
                "There is no file {}. The user gave {}.",
                layout.file, self.files
            ));
        }
        let hands = self.hands.as_mut().ok_or("This cannot be done here.")?;
        let task = SheetTask::Layout(layout);
        let done = hands.work(&self.scratch, &task)?;
        let mut about = match done.about {
            Value::Object(about) => Value::Object(about),
            _ => json!({}),
        };
        if done.ops.is_empty() {
            about["note"] = json!("It looks so already. No suggestion was made.");
            return Ok(about);
        }
        let label = task.label(&self.scratch);
        let id = self.propose(label.clone(), done.ops)?;
        Ok(self.proposed(id, &label, about))
    }

    /// The request speaks of more than cells: the tools for it go along from
    /// the start. Others would pay for them in every round.
    pub fn about(mut self, request: &str) -> Self {
        self.design = asks_for_design(request);
        self
    }

    /// The tools of this request.
    pub fn tools(&self) -> Vec<ToolDefinition> {
        let mut all = super::definitions();
        if self.has_files() {
            all.push(self.layout_definition());
        }
        if let Some(hands) = &self.hands {
            match self.design {
                true => all.extend(definitions(&hands.looks())),
                false => all.push(ToolDefinition::function(
                    MORE,
                    "Get the tools for real tables with styles and totals, pivot tables, dashboards, Goal Seek and scenarios, sparklines, printing, and to look at a sheet.",
                    object(json!({}), &[]),
                )),
            }
        }
        all
    }

    pub(super) fn send_more(&mut self) -> Vec<ToolDefinition> {
        if !std::mem::take(&mut self.design_wanted) || self.design {
            return Vec::new();
        }
        self.design = true;
        let hands = self.hands.as_ref();
        hands.map(|h| definitions(&h.looks())).unwrap_or_default()
    }

    /// Records by the name of a table or by their cells.
    fn records(&self, name: &str) -> Result<Range, String> {
        let wb = &self.scratch;
        let wanted = name.trim().trim_start_matches('=');
        for (sheet, s) in wb.sheets.iter().enumerate() {
            let table = s
                .tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(wanted));
            if let Some(t) = table {
                let r = t.range;
                let bottom = r.bottom - u32::from(t.totals && r.bottom > r.top);
                return Ok(Range {
                    sheet,
                    first: ed_model::sheet::CellRef {
                        row: r.top,
                        col: r.left,
                    },
                    last: ed_model::sheet::CellRef {
                        row: bottom,
                        col: r.right,
                    },
                });
            }
        }
        // A sheet's name stands for all that is on it.
        let at = match crate::address::find_sheet(wb, wanted.trim_matches('\'')) {
            Some(sheet) => {
                let used = used_extent(&wb.sheets[sheet]);
                let (first, last) = used.ok_or_else(|| format!("{wanted} is empty."))?;
                return Ok(Range { sheet, first, last });
            }
            None => parse_range(wanted, wb, self.default_sheet)?,
        };
        used_extent(&wb.sheets[at.sheet])
            .and_then(|used| super::clip(&at, used))
            .ok_or_else(|| format!("{} is empty.", range_name(wb, &at)))
    }

    fn one_cell(&self, text: &str, what: &str) -> Result<Range, String> {
        match text.trim() {
            "" => Err(format!("Give {what}, one cell such as B3.")),
            text => parse_cell(text, &self.scratch, self.default_sheet),
        }
    }

    fn scenarios(&self, args: WhatIfArgs) -> Result<SheetTask, String> {
        let count = args.scenarios.len();
        if count == 0 || count > MAX_SCENARIOS {
            return Err(format!(
                "Give 1 to {MAX_SCENARIOS} scenarios, each with a name and values: {{\"name\": \"Good year\", \"values\": [{{\"cell\": \"B3\", \"value\": 0.1}}]}}."
            ));
        }
        let mut home = None;
        let mut out = Vec::new();
        for s in args.scenarios {
            let mut values = Vec::new();
            for v in s.values {
                let at = self.one_cell(&v.cell, "the cell of each value")?;
                if *home.get_or_insert(at.sheet) != at.sheet {
                    return Err("All cells of the scenarios must be on one sheet.".into());
                }
                let content = match &v.value {
                    Value::Number(n) => number_to_text(n.as_f64().unwrap_or_default()),
                    Value::String(s) => s.trim().to_owned(),
                    other => return Err(format!("{other} cannot stand in a cell.")),
                };
                values.push((at, content));
            }
            if s.name.trim().is_empty() || values.is_empty() {
                return Err("Every scenario needs a name and values for some cells.".into());
            }
            out.push(ScenarioOf {
                name: s.name.trim().to_owned(),
                note: s.note,
                values,
            });
        }
        let results = args
            .results
            .iter()
            .map(|r| parse_range(r, &self.scratch, self.default_sheet));
        let results = results.collect::<Result<Vec<_>, _>>()?;
        let home = home.unwrap_or(self.default_sheet);
        if results.iter().any(|r| r.sheet != home) {
            return Err("The results must be on the sheet of the cells that change.".into());
        }
        Ok(SheetTask::Scenarios(home, out, results))
    }

    fn task(&self, call: Call<'_>) -> Result<SheetTask, String> {
        let wb = &self.scratch;
        Ok(match call.name {
            "make_table" => {
                let args: MakeTable = call.args()?;
                SheetTask::Table(self.records(&args.range)?, args)
            }
            "pivot_table" => {
                let mut args: MakePivot = call.args()?;
                if args.values.is_empty() {
                    return Err(
                        r#"Give at least one value, such as {"column": "Amount", "calc": "sum"}."#
                            .into(),
                    );
                }
                let place = match args.place.as_deref().map(str::trim) {
                    None | Some("") => None,
                    Some(at) => Some(parse_cell(at, wb, self.default_sheet)?),
                };
                let source = self.records(&args.source)?;
                if !wb
                    .sheets
                    .iter()
                    .flat_map(|s| &s.tables)
                    .any(|t| t.name.eq_ignore_ascii_case(args.source.trim()))
                {
                    let whole = range_name(wb, &source);
                    args.source = match whole.contains('!') {
                        true => whole,
                        false => format!(
                            "{}!{whole}",
                            crate::address::quote_sheet(&wb.sheets[source.sheet].name)
                        ),
                    };
                }
                SheetTask::Pivot(place, args)
            }
            "dashboard" => {
                let args: Dashboard = call.args()?;
                if args.items.is_empty() || args.items.len() > MAX_PARTS {
                    return Err(format!("Give 1 to {MAX_PARTS} items."));
                }
                if let Some(why) = args.items.iter().find_map(lacks) {
                    return Err(why.into());
                }
                let source = |p: &DashPart| match p.source.trim() {
                    "" => Ok(None),
                    s => self.records(s).map(Some),
                };
                let sources = args.items.iter().map(source).collect::<Result<_, _>>()?;
                SheetTask::Dashboard(args, sources)
            }
            "what_if" => {
                let args: WhatIfArgs = call.args()?;
                match args.kind {
                    WhatIfKind::Scenarios => self.scenarios(args)?,
                    WhatIfKind::GoalSeek => {
                        let goal = args
                            .goal
                            .filter(|g| g.is_finite())
                            .ok_or("Give goal, the number that result should show.")?;
                        let result = self.one_cell(
                            args.result.as_deref().unwrap_or(""),
                            "result, the cell with the formula",
                        )?;
                        let change = self.one_cell(
                            args.change.as_deref().unwrap_or(""),
                            "change, the cell whose value may change",
                        )?;
                        SheetTask::Goal(result, goal, change)
                    }
                }
            }
            "sparklines" => {
                let args: SparksArgs = call.args()?;
                let source = parse_range(&args.source, wb, self.default_sheet)?;
                let to = parse_range(&args.cells, wb, self.default_sheet)?;
                if to.cell_count() > 1_000 {
                    return Err("At most 1000 sparklines in one call.".into());
                }
                SheetTask::Sparks(args.kind.unwrap_or_else(|| "line".into()), source, to)
            }
            _ => {
                let args: PrintArgs = call.args()?;
                let sheet = sheet_arg(wb, args.sheet.as_deref(), self.default_sheet)?;
                if (PrintArgs {
                    sheet: None,
                    ..args.clone()
                }) == PrintArgs::default()
                {
                    return Err("Say what to set: paper, landscape, margins, fit_wide, fit_high, area, repeat_rows, header, footer or gridlines.".into());
                }
                let area = args
                    .area
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty());
                let area = area.map(|a| parse_range(a, wb, sheet)).transpose()?;
                SheetTask::Print(sheet, args, area)
            }
        })
    }

    pub(super) fn design_call(&mut self, call: Call<'_>) -> Result<Value, String> {
        if call.name == "look" {
            return self.look(call.args()?);
        }
        let task = self.task(call)?;
        let before = self.scratch.sheets.len();
        let hands = self.hands.as_mut().ok_or("This cannot be done here.")?;
        let done = hands.work(&self.scratch, &task)?;
        if let SheetTask::Goal(_, goal, change) = &task {
            let Some(value) = done.found else {
                return Err(format!(
                    "No value in {} makes it {}. {}",
                    cell_name(change.first),
                    number_to_text(*goal),
                    done.about["nearest"].as_str().unwrap_or_default()
                ));
            };
            // As any value the model sets: it says what else changes.
            let args = json!({"start": range_name(&self.scratch, change), "rows": [[value]]});
            let args = serde_json::from_value(args).map_err(|e| e.to_string())?;
            let mut out = self.set_cells(args)?;
            out["found"] = json!(value);
            return Ok(out);
        }
        if done.ops.is_empty() {
            return Ok(json!({"note": "It is so already. No suggestion was made."}));
        }
        let label = task.label(&self.scratch);
        let id = self.propose(label.clone(), done.ops)?;
        let mut about = match done.about {
            Value::Object(about) => Value::Object(about),
            _ => json!({}),
        };
        // What a look would say about it, so that none is needed.
        let new = about["sheet"].as_str();
        let new = new.and_then(|n| crate::address::find_sheet(&self.scratch, n));
        self.made = match (&task, new.filter(|_| self.scratch.sheets.len() > before)) {
            (_, Some(sheet)) => self.whole_sheet(sheet),
            (SheetTask::Table(r, _) | SheetTask::Sparks(_, _, r), _) => Some(*r),
            (SheetTask::Pivot(Some(r), _), _) => self.whole_sheet(r.sheet),
            (SheetTask::Print(sheet, ..), _) => self.whole_sheet(*sheet),
            _ => self.made,
        };
        if let SheetTask::Dashboard(..) = &task
            && let (Some(at), Some(hands)) = (self.made, self.hands.as_mut())
            && let Ok(seen) = hands.look(&self.scratch, &at, false)
            && !seen.problems.is_empty()
        {
            about["problems"] = json!(seen.problems);
        }
        Ok(self.proposed(id, &label, about))
    }

    fn whole_sheet(&self, sheet: usize) -> Option<Range> {
        let (first, last) = used_extent(self.scratch.sheets.get(sheet)?)?;
        Some(Range { sheet, first, last })
    }

    fn look(&mut self, args: LookArgs) -> Result<Value, String> {
        if self.looks >= MAX_LOOKS {
            return Err(format!(
                "You have looked {MAX_LOOKS} times, which is enough. Tell the user what you made."
            ));
        }
        let at = match args.range.as_deref().map(str::trim) {
            None | Some("") => match self.made {
                Some(at) => at,
                None => self
                    .whole_sheet(self.default_sheet)
                    .ok_or("The sheet is empty.")?,
            },
            Some(name) => self.records(name)?,
        };
        let sees = self.sees;
        let hands = self
            .hands
            .as_mut()
            .ok_or("Sheets cannot be looked at here.")?;
        let seen = hands.look(&self.scratch, &at, sees)?;
        self.looks += 1;
        let mut out =
            json!({"range": range_name(&self.scratch, &at), "looks_left": MAX_LOOKS - self.looks});
        out["problems"] = match seen.problems.is_empty() {
            true => json!("none found"),
            false => json!(seen.problems),
        };
        if let Some(picture) = seen.picture.filter(|_| sees) {
            out["picture"] = json!("shows its first page");
            self.pictures.push(picture);
        }
        Ok(out)
    }
}
