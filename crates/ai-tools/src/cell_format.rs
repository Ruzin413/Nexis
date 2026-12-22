//! The look of cells: what a tool call asks for, and the operations that
//! give it to ranges.

use std::collections::{BTreeMap, HashMap};

use ed_formula::{column_name, number_to_text};
use ed_model::sheet::{
    Border, BorderLine, Borders, CellRef, CellValue, HAlign, Sheet, Style, StyleId, VAlign,
    Workbook,
};
use ed_model::sheet_ops::{MAX_COL_WIDTH, MAX_COLS, MAX_ROWS, SheetOp};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::address::{Range, area_name, parse_range};
use crate::tools::{MAX_EDIT_CELLS, used_extent};

const MAX_NUMBER_FORMAT: usize = 255;
/// Widths "auto" gives, in characters.
const AUTO_WIDTH: std::ops::RangeInclusive<f64> = 8.0..=50.0;
/// Cells looked at to find a width.
const AUTO_CELLS: usize = 20_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FormatArgs {
    pub range: String,
    pub number_format: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub font_color: Option<String>,
    pub fill_color: Option<String>,
    pub align: Option<AlignArg>,
    pub vertical: Option<VerticalArg>,
    pub wrap: Option<bool>,
    pub borders: Option<BordersArg>,
    pub border_line: Option<LineArg>,
    pub border_color: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AlignArg {
    General,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum VerticalArg {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BordersArg {
    All,
    Outside,
    Top,
    Bottom,
    None,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LineArg {
    Thin,
    Medium,
    Thick,
    Double,
    Dotted,
    Dashed,
}

/// The fields of a format in a schema.
pub(crate) fn format_schema(range: Value) -> Value {
    let color = json!({"type": "string", "description": "#RRGGBB, or none to remove."});
    json!({
        "type": "object",
        "properties": {
            "range": range,
            "number_format": {"type": "string", "description": "Excel number format, such as #,##0.00, 0%, yyyy-mm-dd, or General."},
            "bold": {"type": "boolean"},
            "italic": {"type": "boolean"},
            "underline": {"type": "boolean"},
            "strike": {"type": "boolean"},
            "font": {"type": "string"},
            "size": {"type": "number", "description": "In points."},
            "font_color": color,
            "fill_color": color,
            "align": {"type": "string", "enum": ["general", "left", "center", "right", "justify"]},
            "vertical": {"type": "string", "enum": ["top", "center", "bottom"]},
            "wrap": {"type": "boolean", "description": "Break long text into lines."},
            "borders": {"type": "string", "enum": ["all", "outside", "top", "bottom", "none"], "description": "Lines around every cell, around the range, or only above or below it."},
            "border_line": {"type": "string", "enum": ["thin", "medium", "thick", "double", "dotted", "dashed"]},
            "border_color": color,
        },
        "required": ["range"],
        "additionalProperties": false,
    })
}

/// What changes in a style; `None` stays as it is.
#[derive(Default)]
pub(crate) struct StyleChange {
    number_format: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    font: Option<String>,
    size: Option<f64>,
    font_color: Option<Option<u32>>,
    fill_color: Option<Option<u32>>,
    align: Option<HAlign>,
    vertical: Option<VAlign>,
    wrap: Option<bool>,
    borders: Option<(BordersArg, Border)>,
}

/// The sides of the range that a cell is on: top, bottom, left, right.
type Sides = [bool; 4];

impl StyleChange {
    pub fn number_format(format: &str) -> Self {
        Self {
            number_format: Some(format.to_owned()),
            ..Self::default()
        }
    }

    pub fn from_args(args: &FormatArgs) -> Result<Self, String> {
        let number_format = match &args.number_format {
            Some(f) if f.chars().count() > MAX_NUMBER_FORMAT => {
                return Err("number_format is too long.".to_owned());
            }
            Some(f) if f.trim().eq_ignore_ascii_case("general") => Some(String::new()),
            other => other.clone(),
        };
        let font = match args.font.as_deref().map(str::trim) {
            Some(f)
                if f.is_empty() || f.chars().count() > 31 || f.chars().any(char::is_control) =>
            {
                return Err("font must be a font name, such as Calibri.".to_owned());
            }
            other => other.map(str::to_owned),
        };
        if args.size.is_some_and(|s| !(1.0..=409.0).contains(&s)) {
            return Err("size is in points, from 1 to 409.".to_owned());
        }
        let line = Border {
            line: match args.border_line.unwrap_or(LineArg::Thin) {
                LineArg::Thin => BorderLine::Thin,
                LineArg::Medium => BorderLine::Medium,
                LineArg::Thick => BorderLine::Thick,
                LineArg::Double => BorderLine::Double,
                LineArg::Dotted => BorderLine::Dotted,
                LineArg::Dashed => BorderLine::Dashed,
            },
            color: args
                .border_color
                .as_deref()
                .map(parse_color)
                .transpose()?
                .flatten(),
        };
        // A line or a colour alone is for all borders.
        let borders = args.borders.or_else(|| {
            let named = args.border_line.is_some() || args.border_color.is_some();
            named.then_some(BordersArg::All)
        });
        let change = Self {
            number_format,
            bold: args.bold,
            italic: args.italic,
            underline: args.underline,
            strike: args.strike,
            font,
            size: args.size,
            font_color: args.font_color.as_deref().map(parse_color).transpose()?,
            fill_color: args.fill_color.as_deref().map(parse_color).transpose()?,
            align: args.align.map(|a| match a {
                AlignArg::General => HAlign::General,
                AlignArg::Left => HAlign::Left,
                AlignArg::Center => HAlign::Center,
                AlignArg::Right => HAlign::Right,
                AlignArg::Justify => HAlign::Justify,
            }),
            vertical: args.vertical.map(|v| match v {
                VerticalArg::Top => VAlign::Top,
                VerticalArg::Center => VAlign::Center,
                VerticalArg::Bottom => VAlign::Bottom,
            }),
            wrap: args.wrap,
            borders: borders.map(|b| (b, line)),
        };
        if change.describe() == json!({}) {
            return Err(
                "Give at least one thing to change, such as number_format, bold, fill_color, align or borders."
                    .to_owned(),
            );
        }
        Ok(change)
    }

    fn apply(&self, mut style: Style, sides: Sides) -> Style {
        fn set<T: Clone>(to: &mut T, from: &Option<T>) {
            if let Some(v) = from {
                to.clone_from(v);
            }
        }
        set(&mut style.number_format, &self.number_format);
        set(&mut style.bold, &self.bold);
        set(&mut style.italic, &self.italic);
        set(&mut style.underline, &self.underline);
        set(&mut style.strike, &self.strike);
        set(&mut style.font_color, &self.font_color);
        set(&mut style.fill_color, &self.fill_color);
        set(&mut style.h_align, &self.align);
        set(&mut style.v_align, &self.vertical);
        set(&mut style.wrap, &self.wrap);
        if self.font.is_some() {
            style.font_name.clone_from(&self.font);
        }
        if self.size.is_some() {
            style.font_size = self.size;
        }
        if let Some((which, line)) = self.borders {
            let [top, bottom, left, right] = sides;
            let wanted = match which {
                BordersArg::None => {
                    style.borders = Borders::default();
                    [false; 4]
                }
                BordersArg::All => [true; 4],
                BordersArg::Outside => [top, bottom, left, right],
                BordersArg::Top => [top, false, false, false],
                BordersArg::Bottom => [false, bottom, false, false],
            };
            let b = &mut style.borders;
            for (side, on) in [&mut b.top, &mut b.bottom, &mut b.left, &mut b.right]
                .into_iter()
                .zip(wanted)
            {
                if on {
                    *side = Some(line);
                }
            }
        }
        style
    }

    pub fn describe(&self) -> Value {
        let color = |c: Option<u32>| c.map_or_else(|| "none".to_owned(), |c| format!("#{c:06X}"));
        let mut out = Map::new();
        let mut say = |name: &str, value: Option<Value>| {
            if let Some(v) = value {
                out.insert(name.to_owned(), v);
            }
        };
        let format = self.number_format.as_deref();
        say(
            "number_format",
            format.map(|f| json!(if f.is_empty() { "General" } else { f })),
        );
        say("bold", self.bold.map(Value::from));
        say("italic", self.italic.map(Value::from));
        say("underline", self.underline.map(Value::from));
        say("strike", self.strike.map(Value::from));
        say("font", self.font.as_deref().map(Value::from));
        say("size", self.size.map(Value::from));
        say("font_color", self.font_color.map(|c| json!(color(c))));
        say("fill_color", self.fill_color.map(|c| json!(color(c))));
        say("align", self.align.map(|a| json!(align_name(a))));
        say(
            "vertical",
            self.vertical
                .map(|a| json!(format!("{a:?}").to_lowercase())),
        );
        say("wrap", self.wrap.map(Value::from));
        say(
            "borders",
            self.borders
                .map(|(b, _)| json!(format!("{b:?}").to_lowercase())),
        );
        Value::Object(out)
    }
}

fn align_name(a: HAlign) -> String {
    format!("{a:?}").to_lowercase()
}

/// What sets a style apart from the default one, for the model.
pub(crate) fn style_json(style: &Style) -> Option<Value> {
    let mut out = Map::new();
    if !style.number_format.is_empty() && style.number_format != "General" {
        out.insert("number_format".into(), json!(style.number_format));
    }
    for (name, on) in [
        ("bold", style.bold),
        ("italic", style.italic),
        ("underline", style.underline),
        ("strike", style.strike),
        ("wrap", style.wrap),
        ("borders", style.borders != Borders::default()),
    ] {
        if on {
            out.insert(name.into(), json!(true));
        }
    }
    for (name, color) in [
        ("font_color", style.font_color),
        ("fill_color", style.fill_color),
    ] {
        if let Some(c) = color {
            out.insert(name.into(), json!(format!("#{c:06X}")));
        }
    }
    if style.h_align != HAlign::General {
        out.insert("align".into(), json!(align_name(style.h_align)));
    }
    if let Some(size) = style.font_size {
        out.insert("size".into(), json!(size));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// Gives formats to ranges, one after another, and makes the operations.
pub(crate) struct Styler<'w> {
    workbook: &'w Workbook,
    styles: Vec<Style>,
    /// Cells whose style changes, with the new one.
    now: BTreeMap<(usize, CellRef), StyleId>,
}

impl<'w> Styler<'w> {
    pub fn new(workbook: &'w Workbook) -> Result<Self, String> {
        if workbook.styles.is_empty() {
            // Style 0 would have to be added while cells already use it, and
            // the model cannot undo that.
            return Err(
                "This workbook has no style table, so formatting cannot be proposed.".to_owned(),
            );
        }
        Ok(Self {
            workbook,
            styles: workbook.styles.clone(),
            now: BTreeMap::new(),
        })
    }

    fn style_at(&self, sheet: usize, at: CellRef) -> StyleId {
        let old = || self.workbook.sheets[sheet].style_at(at);
        self.now.get(&(sheet, at)).copied().unwrap_or_else(old)
    }

    fn id_of(&mut self, style: Style) -> Result<StyleId, String> {
        let id = match self.styles.iter().position(|s| *s == style) {
            Some(i) => i,
            None => {
                self.styles.push(style);
                self.styles.len() - 1
            }
        };
        u32::try_from(id)
            .map(StyleId)
            .map_err(|_| "Too many styles.".to_owned())
    }

    /// Formats a range. Whole rows and columns are limited to the part in
    /// use. Gives the cells it covers.
    pub fn format(&mut self, mut range: Range, change: &StyleChange) -> Result<Range, String> {
        let whole_cols = range.first.row == 0 && range.last.row == MAX_ROWS - 1;
        let whole_rows = range.first.col == 0 && range.last.col == MAX_COLS - 1;
        if whole_cols || whole_rows {
            let extent = used_extent(&self.workbook.sheets[range.sheet])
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
        // Most cells of a range look alike.
        let mut made: HashMap<(StyleId, Sides), StyleId> = HashMap::new();
        for row in range.first.row..=range.last.row {
            for col in range.first.col..=range.last.col {
                let at = CellRef { row, col };
                let sides = [
                    row == range.first.row,
                    row == range.last.row,
                    col == range.first.col,
                    col == range.last.col,
                ];
                let old = self.style_at(range.sheet, at);
                let new = match made.get(&(old, sides)) {
                    Some(id) => *id,
                    None => {
                        let base = self.styles.get(old.0 as usize).cloned().unwrap_or_default();
                        let id = self.id_of(change.apply(base, sides))?;
                        made.insert((old, sides), id);
                        id
                    }
                };
                if new != old {
                    self.now.insert((range.sheet, at), new);
                }
            }
        }
        Ok(range)
    }

    /// The operations, and how many cells change.
    pub fn finish(self) -> (Vec<SheetOp>, usize) {
        let added = self.styles.into_iter().skip(self.workbook.styles.len());
        let mut ops: Vec<SheetOp> = added.map(SheetOp::AddStyle).collect();
        let before = ops.len();
        for ((sheet, at), style) in self.now {
            if self.workbook.sheets[sheet].style_at(at) != style {
                ops.push(SheetOp::SetStyle { sheet, at, style });
            }
        }
        let cells = ops.len() - before;
        // Without a cell to change, no style is needed.
        if cells == 0 {
            (Vec::new(), 0)
        } else {
            (ops, cells)
        }
    }
}

// ---------------------------------------------------------------------------
// Column widths

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WidthArgs {
    pub columns: String,
    pub width: Value,
}

pub(crate) fn widths_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "columns": {"type": "string", "description": "B, or B:D."},
                "width": {"type": ["number", "string"], "description": "In characters, or \"auto\" to fit the content."},
            },
            "required": ["columns", "width"],
            "additionalProperties": false,
        },
    })
}

/// The operations that set these widths. `values` are cells about to be set.
pub(crate) fn width_ops(
    workbook: &Workbook,
    sheet: usize,
    widths: &[WidthArgs],
    values: &[(CellRef, CellValue)],
) -> Result<Vec<SheetOp>, String> {
    let mut ops = Vec::new();
    for w in widths {
        let text = w.columns.trim();
        let columns = if text.contains(':') || text.contains('!') {
            parse_range(text, workbook, sheet)
        } else {
            parse_range(&format!("{text}:{text}"), workbook, sheet)
        };
        let columns = columns
            .ok()
            .filter(|r| r.first.row == 0 && r.last.row == MAX_ROWS - 1 && r.cols() <= 1_000)
            .ok_or_else(|| format!("'{text}' names no columns. Give letters, such as B or B:D."))?;
        let auto = || {
            w.width
                .as_str()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("auto"))
        };
        let given = match &w.width {
            Value::Number(n) => n.as_f64(),
            Value::String(t) => t.trim().parse().ok(),
            _ => None,
        };
        if given.is_none() && !auto() {
            return Err("width must be a number of characters, or \"auto\".".to_owned());
        }
        if given.is_some_and(|g| !(0.5..=MAX_COL_WIDTH).contains(&g)) {
            return Err(format!("width must be between 0.5 and {MAX_COL_WIDTH}."));
        }
        let host = &workbook.sheets[columns.sheet];
        for col in columns.first.col..=columns.last.col {
            let width = given.unwrap_or_else(|| fitting(workbook, host, col, values));
            if host.col_widths.get(&col) != Some(&width) {
                ops.push(SheetOp::SetColWidth {
                    sheet: columns.sheet,
                    col,
                    width: Some(width),
                });
            }
        }
    }
    Ok(ops)
}

/// The width a column needs for its content, in characters.
fn fitting(workbook: &Workbook, sheet: &Sheet, col: u32, values: &[(CellRef, CellValue)]) -> f64 {
    let of = |at: CellRef, value: &CellValue| {
        let style = workbook.styles.get(sheet.style_at(at).0 as usize);
        let bold = if style.is_some_and(|s| s.bold) {
            1.1
        } else {
            1.0
        };
        shown_chars(value, style.map_or("", |s| s.number_format.as_str())) * bold
    };
    let old = sheet
        .cells
        .iter()
        .filter(|(at, _)| at.col == col)
        .take(AUTO_CELLS)
        .map(|(at, c)| of(*at, &c.value));
    let new = values
        .iter()
        .filter(|(at, _)| at.col == col)
        .map(|(at, v)| of(*at, v));
    let widest = old.chain(new).fold(0.0, f64::max);
    (widest + 2.0)
        .ceil()
        .clamp(*AUTO_WIDTH.start(), *AUTO_WIDTH.end())
}

/// About how many characters a value takes when it is shown.
fn shown_chars(value: &CellValue, format: &str) -> f64 {
    match value {
        CellValue::Empty => 0.0,
        // Devanagari vowel signs share the width of their letter.
        CellValue::Text(t) => {
            let line = |l: &str| l.chars().filter(|c| !is_sign(*c)).count();
            t.lines().map(line).max().unwrap_or(0) as f64
        }
        CellValue::Number(n) if format.contains('0') => {
            let first = format.split(';').next().unwrap_or(format);
            let decimals = first.split_once('.').map_or(0, |(_, d)| {
                d.chars().take_while(|c| matches!(c, '0' | '#')).count()
            });
            let digits = (n.abs().max(1.0).log10().floor() as usize).min(300) + 1;
            let commas = if first.contains(',') {
                (digits - 1) / 3
            } else {
                0
            };
            (digits + commas + decimals + 3) as f64
        }
        // A date: the format is about as long as what it shows.
        CellValue::Number(_) if !format.is_empty() && format != "General" => {
            format.chars().count() as f64
        }
        CellValue::Number(n) => number_to_text(*n).chars().count() as f64,
        CellValue::Bool(_) => 5.0,
        CellValue::Error(e) => e.chars().count() as f64,
    }
}

pub(crate) fn is_sign(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{900}'..='\u{902}' | '\u{93A}' | '\u{93C}' | '\u{941}'..='\u{948}' | '\u{94D}' | '\u{200C}' | '\u{200D}')
}

/// Column letters and widths that were set, for the model.
pub(crate) fn widths_json(ops: &[SheetOp]) -> Value {
    let all = ops.iter().filter_map(|op| match op {
        SheetOp::SetColWidth { col, width, .. } => Some((column_name(*col), json!(width))),
        _ => None,
    });
    Value::Object(all.collect())
}

/// Ranges of equal formats on a sheet, for the first message.
pub(crate) fn formats_json(workbook: &Workbook, sheet: &Sheet, most: usize) -> Value {
    // Runs along rows, joined downwards while they are as wide.
    let mut done: Vec<(StyleId, CellRef, CellRef)> = Vec::new();
    let mut open: Vec<(StyleId, CellRef, CellRef)> = Vec::new();
    let mut row: Vec<(StyleId, CellRef, CellRef)> = Vec::new();
    let mut close_row = |row: &mut Vec<(StyleId, CellRef, CellRef)>,
                         open: &mut Vec<(StyleId, CellRef, CellRef)>| {
        let mut next = Vec::new();
        for run in row.drain(..) {
            let above = open.iter().position(|(style, first, last)| {
                *style == run.0
                    && last.row + 1 == run.1.row
                    && (first.col, last.col) == (run.1.col, run.2.col)
            });
            next.push(match above {
                Some(i) => (run.0, open.swap_remove(i).1, run.2),
                None => run,
            });
        }
        done.append(open);
        *open = next;
    };
    for (at, cell) in &sheet.cells {
        if row.last().is_some_and(|(_, _, last)| last.row != at.row) {
            close_row(&mut row, &mut open);
        }
        if cell.style == StyleId::default() {
            continue;
        }
        match row.last_mut() {
            Some((style, _, last)) if *style == cell.style && last.col + 1 == at.col => {
                *last = *at;
            }
            _ => row.push((cell.style, *at, *at)),
        }
    }
    close_row(&mut row, &mut open);
    done.append(&mut open);
    done.sort_by_key(|(_, first, _)| *first);
    let formats = done.iter().filter_map(|(style, first, last)| {
        let mut look = style_json(workbook.styles.get(style.0 as usize)?)?;
        look["range"] = json!(area_name(*first, *last));
        Some(look)
    });
    Value::Array(formats.take(most).collect())
}

/// The names of colours that need no guessing.
const COLORS: [(&str, u32); 14] = [
    ("black", 0x000000),
    ("white", 0xFFFFFF),
    ("red", 0xFF0000),
    ("green", 0x008000),
    ("blue", 0x0000FF),
    ("yellow", 0xFFFF00),
    ("orange", 0xFFA500),
    ("purple", 0x800080),
    ("gray", 0x808080),
    ("grey", 0x808080),
    ("navy", 0x000080),
    ("teal", 0x008080),
    ("lightgray", 0xD3D3D3),
    ("lightgrey", 0xD3D3D3),
];

/// `#RRGGBB`, `#RGB` or a plain colour name; `none` removes the colour.
pub(crate) fn parse_color(text: &str) -> Result<Option<u32>, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let name = text.replace([' ', '_', '-'], "").to_ascii_lowercase();
    if let Some((_, rgb)) = COLORS.iter().find(|(n, _)| *n == name) {
        return Ok(Some(*rgb));
    }
    let hex = text.strip_prefix('#').unwrap_or(text);
    let digits = hex.bytes().all(|b| b.is_ascii_hexdigit());
    let full = match hex.len() {
        6 if digits => hex.to_owned(),
        3 if digits && text.starts_with('#') => hex.chars().flat_map(|c| [c, c]).collect(),
        _ => {
            return Err(format!(
                "'{text}' is not a colour. Use #RRGGBB, such as #FF0000 for red, or none."
            ));
        }
    };
    u32::from_str_radix(&full, 16)
        .map(Some)
        .map_err(|e| e.to_string())
}
