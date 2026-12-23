//! Spreadsheet model. Rows and columns are zero-based.

use std::collections::BTreeMap;
use std::sync::Arc;

mod cell_lines;
mod cell_styles;
mod drawing;
pub mod header;
mod links;
pub(crate) mod looks;
mod names;
mod outline;
mod page_setup;
mod pages_theme;
mod parts;
mod pivots;
mod protection;
mod rules;
mod scenarios;
mod sparks;
mod tab;
mod tables;

pub use cell_lines::{Diagonal, Script, UnderlineKind};
pub use cell_styles::{NORMAL_STYLE, NamedStyle, Pattern, PatternKind, Sets, Turn};
pub use drawing::{
    Anchor, ChartPart, Corner, DrawingKind, DrawingLink, EMU_PER_POINT, LinkedTo, ShapePart,
    SheetDrawing,
};
pub use links::{CellLink, MAX_LINK, MAX_LINK_TIP};
pub use looks::{TableLook, TableLooks, Theme, apply_tint, style_names};
pub use names::{DefinedName, Spill, name_problem};
pub use outline::{LineGroup, MAX_LEVEL, Outline, OutlineAxis};
pub use page_setup::{
    Fit, HeaderFooter, HeaderPicture, HeaderTexts, MAX_BREAKS, MAX_HEADER, MAX_MARGIN,
    MAX_PRINT_SCALE, MAX_ZOOM, MIN_PRINT_SCALE, MIN_ZOOM, Margins, PRINT_AREA, PRINT_TITLES,
    PageSetup, Paper, PrintComments, PrintErrors, PrintTitles, Screen, SheetViewKind, Split, Spot,
};
pub use pages_theme::{BookDesign, ThemeColor, ThemeFace, Themed, face_of};
pub use parts::{
    CellRange, Compare, Condition, Criteria, DateGroup, Filter, Frozen, Lines, PartKind, Run, Runs,
    SheetPart, usable_merges,
};
pub use pivots::{
    CacheColumn, LineKind, Pivot, PivotAxis, PivotCache, PivotField, PivotForm, PivotGroup,
    PivotLayout, PivotLine, PivotSort, PivotValue, ShowAs, Summary,
};
pub use protection::{BookProtection, EditRange, Password, Permission, SheetProtection};
pub use rules::{
    Allowed, Bounds, Comment, Look, Message, Relation, Rule, RuleKind, Severity, Stop, TextTest,
    Thread, Validation, cut_ranges, origin,
};

pub use scenarios::{MAX_SCENARIO_CELLS, MAX_SCENARIO_TEXT, Scenario, Scenarios};
pub use sparks::{
    MAX_SPARK_WEIGHT, Spark, SparkBlanks, SparkColors, SparkEnd, SparkGroup, SparkKind, SparkMarks,
    sparks_fit,
};
pub use tab::{SheetState, SheetTab};
pub(crate) use tables::free_name;
pub use tables::{DEFAULT_TABLE_STYLE, Table, TableColumn, Total, escaped, same_name};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum CellValue {
    #[default]
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    /// Excel error text, such as `#DIV/0!`.
    Error(String),
}

/// Index into `Workbook::styles`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct StyleId(pub u32);

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cell {
    pub value: CellValue,
    /// Without the leading `=`. `value` then holds the last result.
    pub formula: Option<String>,
    pub style: StyleId,
    /// For a formula that gives an array and may fill the cells below and to
    /// its right, all it gave. Those cells are not in `Sheet::cells`.
    pub spill: Option<Arc<Spill>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    /// Excel number format code, such as `0.00` or `yyyy-mm-dd`.
    pub number_format: String,
    pub bold: bool,
    pub italic: bool,
    /// 0xRRGGBB
    pub font_color: Option<u32>,
    pub fill_color: Option<u32>,
    /// `None` is the workbook's default font, the one of style 0.
    pub font_name: Option<String>,
    /// Points; `None` is the size of the workbook's default font.
    pub font_size: Option<f64>,
    pub underline: bool,
    /// Counts only with `underline`.
    pub underline_kind: UnderlineKind,
    pub strike: bool,
    pub script: Script,
    pub h_align: HAlign,
    /// Steps of about three digits between the text and the side it is
    /// aligned to. Counts only with [`HAlign::Left`] and [`HAlign::Right`].
    pub indent: u32,
    pub v_align: VAlign,
    /// Breaks text into lines that fit the cell.
    pub wrap: bool,
    pub borders: Borders,
    /// Can be changed while the sheet is protected.
    pub unlocked: bool,
    /// Its formula is not shown while the sheet is protected.
    pub formula_hidden: bool,
    pub turn: Turn,
    /// Text too wide for the cell is drawn smaller.
    pub shrink: bool,
    /// Drawn over `fill_color`.
    pub pattern: Option<Pattern>,
    /// The name of the style the cell was given; `None` is
    /// [`NORMAL_STYLE`]. How the cell looks is all in the fields above.
    pub cell_style: Option<Arc<str>>,
    /// Which of its colors and fonts are those of the theme.
    pub themed: Themed,
}

/// The font of a workbook whose style 0 names none.
pub const DEFAULT_FONT_NAME: &str = "Calibri";
pub const DEFAULT_FONT_SIZE: f64 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum HAlign {
    /// Text left, numbers right, logical values and errors centred.
    #[default]
    General,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
}

/// The lines around a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Borders {
    pub left: Option<Border>,
    pub right: Option<Border>,
    pub top: Option<Border>,
    pub bottom: Option<Border>,
    pub diagonal: Option<Diagonal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Border {
    pub line: BorderLine,
    /// 0xRRGGBB; `None` is automatic, black.
    pub color: Option<u32>,
}

/// The line styles Excel offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BorderLine {
    #[default]
    Thin,
    Medium,
    Thick,
    Double,
    Hair,
    Dotted,
    Dashed,
    MediumDashed,
    DashDot,
    MediumDashDot,
    DashDotDot,
    MediumDashDotDot,
    SlantDashDot,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<CellRef, Cell>,
    /// Only widths that differ from the default, in characters.
    pub col_widths: BTreeMap<u32, f64>,
    /// Formats of whole columns, for cells that are not in `cells`.
    pub col_styles: BTreeMap<u32, StyleId>,
    /// Formats of whole rows. They win over `col_styles`.
    pub row_styles: BTreeMap<u32, StyleId>,
    /// Only heights set by hand, in points.
    pub row_heights: Runs<f64>,
    /// Rows hidden by hand or left out by the filter.
    pub hidden_rows: Lines,
    pub hidden_cols: Lines,
    /// Sorted and apart. The top left cell holds the content.
    pub merges: Vec<CellRange>,
    pub frozen: Frozen,
    pub filter: Option<Box<Filter>>,
    /// Conditional formatting, the most important rule first.
    pub rules: Vec<Rule>,
    pub validations: Vec<Validation>,
    pub comments: BTreeMap<CellRef, Comment>,
    /// The one in front last.
    pub drawings: Vec<SheetDrawing>,
    /// Apart from each other.
    pub tables: Vec<Table>,
    pub pivots: Vec<Pivot>,
    /// Groups of rows and columns.
    pub outline: Outline,
    pub page: PageSetup,
    pub screen: Screen,
    pub spot: Spot,
    pub tab: SheetTab,
    pub links: Vec<CellLink>,
    pub sparks: Vec<SparkGroup>,
    pub protection: SheetProtection,
    pub scenarios: Scenarios,
}

impl Sheet {
    pub fn part(&self, kind: PartKind) -> SheetPart {
        match kind {
            PartKind::Merges => SheetPart::Merges(self.merges.clone()),
            PartKind::RowHeights => SheetPart::RowHeights(self.row_heights.clone()),
            PartKind::HiddenRows => SheetPart::HiddenRows(self.hidden_rows.clone()),
            PartKind::HiddenCols => SheetPart::HiddenCols(self.hidden_cols.clone()),
            PartKind::Frozen => SheetPart::Frozen(self.frozen),
            PartKind::Filter => SheetPart::Filter(self.filter.clone()),
            PartKind::Rules => SheetPart::Rules(self.rules.clone()),
            PartKind::Validations => SheetPart::Validations(self.validations.clone()),
            PartKind::Comments => SheetPart::Comments(self.comments.clone()),
            PartKind::Drawings => SheetPart::Drawings(self.drawings.clone()),
            PartKind::Tables => SheetPart::Tables(self.tables.clone()),
            PartKind::Pivots => SheetPart::Pivots(self.pivots.clone()),
            PartKind::Outline => SheetPart::Outline(Box::new(self.outline.clone())),
            PartKind::PageSetup => SheetPart::PageSetup(Box::new(self.page.clone())),
            PartKind::Screen => SheetPart::Screen(self.screen.clone()),
            PartKind::Tab => SheetPart::Tab(self.tab),
            PartKind::Links => SheetPart::Links(self.links.clone()),
            PartKind::Sparks => SheetPart::Sparks(self.sparks.clone()),
            PartKind::Protection => SheetPart::Protection(Box::new(self.protection.clone())),
            PartKind::Scenarios => SheetPart::Scenarios(Box::new(self.scenarios.clone())),
        }
    }

    /// Replaces a part and returns the old one.
    pub(crate) fn set_part(&mut self, part: SheetPart) -> SheetPart {
        use std::mem::replace;
        match part {
            SheetPart::Merges(v) => SheetPart::Merges(replace(&mut self.merges, v)),
            SheetPart::RowHeights(v) => SheetPart::RowHeights(replace(&mut self.row_heights, v)),
            SheetPart::HiddenRows(v) => SheetPart::HiddenRows(replace(&mut self.hidden_rows, v)),
            SheetPart::HiddenCols(v) => SheetPart::HiddenCols(replace(&mut self.hidden_cols, v)),
            SheetPart::Frozen(v) => SheetPart::Frozen(replace(&mut self.frozen, v)),
            SheetPart::Filter(v) => SheetPart::Filter(replace(&mut self.filter, v)),
            SheetPart::Rules(v) => SheetPart::Rules(replace(&mut self.rules, v)),
            SheetPart::Validations(v) => SheetPart::Validations(replace(&mut self.validations, v)),
            SheetPart::Comments(v) => SheetPart::Comments(replace(&mut self.comments, v)),
            SheetPart::Drawings(v) => SheetPart::Drawings(replace(&mut self.drawings, v)),
            SheetPart::Tables(v) => SheetPart::Tables(replace(&mut self.tables, v)),
            SheetPart::Pivots(v) => SheetPart::Pivots(replace(&mut self.pivots, v)),
            SheetPart::Outline(v) => SheetPart::Outline(Box::new(replace(&mut self.outline, *v))),
            SheetPart::PageSetup(v) => SheetPart::PageSetup(Box::new(replace(&mut self.page, *v))),
            SheetPart::Screen(v) => SheetPart::Screen(replace(&mut self.screen, v)),
            SheetPart::Tab(v) => SheetPart::Tab(replace(&mut self.tab, v)),
            SheetPart::Links(v) => SheetPart::Links(replace(&mut self.links, v)),
            SheetPart::Sparks(v) => SheetPart::Sparks(replace(&mut self.sparks, v)),
            SheetPart::Protection(v) => {
                SheetPart::Protection(Box::new(replace(&mut self.protection, *v)))
            }
            SheetPart::Scenarios(v) => {
                SheetPart::Scenarios(Box::new(replace(&mut self.scenarios, *v)))
            }
        }
    }

    /// The style of a cell at `at` that is not in `cells`.
    pub fn band_style(&self, at: CellRef) -> StyleId {
        self.row_styles
            .get(&at.row)
            .or_else(|| self.col_styles.get(&at.col))
            .copied()
            .unwrap_or_default()
    }

    /// The style of the cell at `at`, whether it exists or not.
    pub fn style_at(&self, at: CellRef) -> StyleId {
        self.cells
            .get(&at)
            .map_or_else(|| self.band_style(at), |c| c.style)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    /// Entry 0 is the default style.
    pub styles: Vec<Style>,
    /// Dates count from 1904 instead of 1900.
    pub date1904: bool,
    /// Formulas wait until the user asks for their results.
    pub manual_calc: bool,
    pub names: Vec<DefinedName>,
    /// What the styles of tables take their colours from.
    pub theme: Theme,
    /// The whole theme, with the colors above; see [`Workbook::design`].
    pub design: Option<Arc<crate::doc::Theme>>,
    pub protection: BookProtection,
    /// The named styles of the file, those every workbook has among them.
    pub cell_styles: Vec<NamedStyle>,
}
