//! Editing commands the chrome sends to whichever editor is shown. Editor
//! views handle them; the shell dispatches them from its buttons.

mod equation;
mod sheet_chart;
mod sheet_data;
mod sheet_formula;
mod sheet_more;
mod sheet_objects;
mod sheet_page;
mod sheet_paste;
mod sheet_tabs;
mod sheet_view;
mod slides_changes;
mod slides_chart;
mod slides_clip;
mod slides_design;
mod slides_effects;
mod slides_home;
mod slides_insert;
mod slides_object;
mod slides_review;
mod slides_sections;
mod slides_shape;
mod slides_show;
mod slides_table;
mod slides_view;
mod word_header;
mod word_home;
mod word_layout;
mod word_object;
mod word_refs;
mod word_refs_mail;
mod word_review;

use gpui::SharedString;

pub use equation::{EquationCommand, EquationState};
pub use sheet_chart::{ChartCommand, ChartState, LegendPlace};
pub use sheet_data::{
    CellStyleShown, ClearChoice, DataCommand, FormatPage, LookCommand, LookState,
};
pub use sheet_formula::{FormulaCommand, FormulasState, FunctionLibrary, FunctionShelf};
pub use sheet_more::{
    ProtectCommand, SheetMore, SheetMoreCommand, SheetReview, SheetSpark, SparkCommand, SparkLook,
    SparkPart,
};
pub use sheet_objects::{SheetObject, SheetObjectCommand};
pub use sheet_page::{
    HEADER_PRESETS, HeaderField, HeaderSwitch, PageCommand, PageState, SheetDesign,
    SheetDesignState, SheetHeaderState, SheetPageView,
};
pub use sheet_paste::SheetPasteCommand;
pub use sheet_tabs::{SheetTabCommand, SheetTabState};
pub use sheet_view::{SheetViewCommand, SheetViewState};

use crate::shell::{
    PivotCommand, SheetPivot, SheetTable, StyleTiles, TableCommand as SheetTableCommand,
};
pub use slides_changes::{
    LatePicture, OfferedChange, SlideChangeCommand, SlideChangeState, SlideSound,
};
pub use slides_chart::{
    SlideChartColors, SlideChartCommand, SlideChartPart, SlideChartState, SlideChartStyle,
};
pub use slides_clip::{ClipBegin, SlideClipCommand, SlideClipState};
pub use slides_design::{SLIDE_SIZES, SlideDesignCommand, SlideDesignState};
pub use slides_effects::{OfferedEffect, SlideEffectCommand, SlideEffectState};
pub use slides_home::{SlideAnchor, SlideHomeCommand, SlideHomeState, SlideTextTurn};
pub use slides_insert::{FancyPicture, InsertCommand, SlideFancyState, SlideInsertState};
pub use slides_object::{SlideObject, SlideObjectState};
pub use slides_review::{SlideReviewCommand, SlideReviewPane, SlideReviewState};
pub use slides_sections::{SectionCommand, SlideLayoutPicture, SlidePageCommand, SlidePageState};
pub use slides_shape::{SlideShapeCommand, SlideShapeState};
pub use slides_show::{SlideShowCommand, SlideShowState};
pub use slides_table::{
    SLIDE_TABLE_PARTS, SlideCellLines, SlideTableCommand, SlideTableLook, SlideTablePick,
    SlideTableState,
};
pub use slides_view::{
    MasterCommand, PlaceKind, SlideMasterState, SlideTones, SlideViewCommand, SlideViewState,
};
pub use word_header::{
    HeaderCommand, HeaderPages, HeaderState, NUMBER_FORMATS, NUMBER_LOOKS, NumberPlace, Numbering,
};
pub use word_home::{HomeCommand, HomeState, TextCase, TextLines, TextUnderline};
pub use word_layout::{
    ColumnKind, LayoutCommand, LayoutDialog, LayoutState, LineCount, OutlineCommand, ParaSpace,
    SectionBreak, TextView,
};
pub use word_object::{
    ObjectAlign, ObjectKind, ObjectOrder, ObjectWrap, WordObjectCommand, WordObjectState,
};
pub use word_refs::{PROPERTIES, QuickParts, RefsCommand};
pub use word_refs_mail::{MAIL_KINDS, MailColumns, MailCommand, MailState};
pub use word_review::{CompareWith, Restrict, ReviewCommand, ReviewState, ShowMarkup};

gpui::actions!(
    editor,
    [
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        /// What was copied, in the look of the place it goes to.
        PasteOurs,
        /// The same in the look that it had there.
        PasteTheirs,
        /// Only the words of what was copied.
        PasteText,
        Bold,
        Italic,
        Percent,
        AutoSum
    ]
);

/// Paragraph alignment as the ribbon shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParaAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// The styles the Word ribbon offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleName {
    Normal,
    Heading1,
    Heading2,
    Title,
}

/// Formatting the Word ribbon asks the document for.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatCommand {
    Bold,
    Italic,
    Underline,
    Strike,
    Align(ParaAlign),
    Bullets,
    Numbers,
    /// More or less indent; a list level in a list.
    Indent(bool),
    Style(StyleName),
    /// Points.
    Size(f32),
    /// Points up or down one step of the size list.
    Grow(bool),
    Font(String),
    /// 0xRRGGBB, or `None` for automatic.
    Color(Option<u32>),
    /// 0xRRGGBB of a Word highlight colour, or `None` for none.
    Highlight(Option<u32>),
    /// Lines: 1.0, 1.15, 1.5, 2.0.
    LineSpacing(f32),
    /// Space before and after paragraphs, in points.
    ParaSpacing(f32, f32),
}

/// Formatting at the Word page's caret, for the ribbon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormatState {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub align: ParaAlign,
    /// The paragraph style's name.
    pub style: Option<String>,
    pub bullets: bool,
    pub numbers: bool,
    /// Points; `None` when mixed.
    pub size: Option<f32>,
    pub font: Option<String>,
    /// 0xRRGGBB; `None` for automatic.
    pub color: Option<u32>,
}

/// Commands only the Word ribbon has. Every area has an enum of its own,
/// carried out in a file of its own in the app's `view` folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordCommand {
    /// Opens the bar over the page that finds text.
    Find,
    Replace,
    /// Takes the format of the selection for the next text selected.
    FormatPainter,
    List(WordList),
    /// Place in [`WordCatalog::styles`].
    Style(usize),
    /// The paragraph's style takes its look.
    UpdateStyle,
    /// Opens the bar that asks for the name of a new style.
    NewStyle,
    /// Shows or hides the list of all styles beside the page.
    StylePane,
    /// Edit the header or footer of the page the caret is on.
    Header,
    Footer,
    /// Back from a header or footer to the text.
    CloseHeader,
    PageNumber,
    PageCount,
    HeaderFooter(HeaderCommand),
    Home(HomeCommand),
    PageBreak,
    /// Opens the bar that edits the link at the caret.
    Link,
    InsertTable {
        rows: usize,
        columns: usize,
    },
    Table(WordTable),
    Layout(LayoutCommand),
    View(ViewCommand),
    Review(ReviewCommand),
    Refs(RefsCommand),
    Mail(MailCommand),
    /// Pictures, shapes and other things on the page.
    Object(WordObjectCommand),
    Equation(EquationCommand),
    Design(DesignCommand),
}

/// How the document is shown, on the View tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewCommand {
    /// Percent.
    Zoom(u16),
    Fit(PageFit),
    /// Shows or hides the list of headings.
    Navigation,
    Ruler,
    /// Lines on the pages to put objects at.
    Grid,
    Show(TextView),
    Outline(OutlineCommand),
    /// Two parts of the window for two places, or one again.
    Split,
}

/// What fills the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageFit {
    Page,
    /// Whole pages side by side, as many as fit.
    Several,
    Width,
}

/// The look of the whole document, on the Design tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignCommand {
    /// Places in [`WordCatalog::themes`] and [`WordCatalog::effects`].
    Theme(usize),
    Effects(usize),
    /// The theme of another file, and a file for this theme.
    BrowseTheme,
    SaveTheme,
    /// This look for new documents.
    AskDefault,
    /// Places in [`WordCatalog::colors`] and [`WordCatalog::fonts`].
    Colors(usize),
    Fonts(usize),
    /// Places in [`WordCatalog::style_sets`] and
    /// [`WordCatalog::para_spacings`].
    StyleSet(usize),
    ParaSpacing(usize),
    /// Place in [`WATERMARKS`].
    Watermark {
        text: usize,
        diagonal: bool,
    },
    AskWatermark,
    NoWatermark,
    PageColor(crate::colors::Paint),
    AskBorders,
    Letters(LetterCommand),
}

/// The effects of the selected letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetterCommand {
    /// Place in [`WordCatalog::fancy`].
    Look(usize),
    /// Row by row: down right, down, down left, right, all sides ...
    Shadow(Option<usize>),
    /// Short, half and full; touching, a little lower and lower.
    Reflection(Option<usize>),
    /// The accent, from 0, and points.
    Glow(Option<(usize, u8)>),
    /// Place in the colors of the theme.
    Outline(Option<usize>),
    Plain,
    Ask,
}

/// The words of ready watermarks.
pub const WATERMARKS: [&str; 6] = [
    "CONFIDENTIAL",
    "DO NOT COPY",
    "DRAFT",
    "SAMPLE",
    "ASAP",
    "URGENT",
];

/// Commands for the lists of a Word document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordList {
    /// Place in [`BULLETS`].
    Bullet(usize),
    /// Place in [`NUMBERINGS`].
    Number(usize),
    /// Place in [`MULTILEVELS`].
    Levels(usize),
    Remove,
    /// Counts from 1 again at the caret.
    Restart,
    /// Goes on from the list before.
    Continue,
    /// Opens the bar that asks for the number to start with.
    StartAt,
    /// Numbers for the headings, or none if they have some.
    Headings {
        devanagari: bool,
    },
}

/// Bullets with their names, in the editor's order.
pub const BULLETS: [(&str, &str); 8] = [
    ("\u{2022}", "Dot"),
    ("\u{25e6}", "Circle"),
    ("\u{25aa}", "Square"),
    ("\u{2013}", "Dash"),
    ("\u{27a2}", "Arrow"),
    ("\u{2713}", "Tick"),
    ("\u{25c6}", "Diamond"),
    ("\u{2605}", "Star"),
];
/// Ways to number, in the editor's order.
pub const NUMBERINGS: [&str; 9] = [
    "1.  2.  3.",
    "1)  2)  3)",
    "१.  २.  ३.",
    "क)  ख)  ग)",
    "a)  b)  c)",
    "a.  b.  c.",
    "A.  B.  C.",
    "i.  ii.  iii.",
    "I.  II.  III.",
];
/// Lists with a look for every level, in the editor's order.
pub const MULTILEVELS: [&str; 5] = [
    "1.   a)   i.",
    "1.   1.1.   1.1.1.",
    "I.   A.   1.",
    "१.   क)   i.",
    "१.   १.१.   १.१.१.",
];

/// Commands of the Word ribbon's Table tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordTable {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRows,
    DeleteColumns,
    DeleteTable,
    Merge,
    /// One of each takes a merged cell apart.
    Split {
        columns: usize,
        rows: usize,
    },
    /// 0xRRGGBB, or `None` for no fill.
    Fill(Option<u32>),
    VAlign(CellVAlign),
    Lines(CellLines),
    EvenColumns,
    /// Place in [`TABLE_DESIGNS`].
    Design(usize),
    /// Place in [`TABLE_PARTS`].
    Part(usize),
    /// The first row again on every page.
    RepeatHeader,
}

/// Which lines of the selected cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellLines {
    None,
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
}

/// Designs of Word tables with the colours of their first row and bands,
/// in the order of the editor's.
pub const TABLE_DESIGNS: [(&str, u32, u32); 7] = [
    ("Table Grid", 0xFFFFFF, 0xFFFFFF),
    ("Grid Table Light", 0xF2F2F2, 0xFFFFFF),
    ("Plain Table", 0xFFFFFF, 0xF2F2F2),
    ("Dark header", 0x000000, 0xCCCCCC),
    ("Blue header", 0x4472C4, 0xD9E2F3),
    ("Orange header", 0xED7D31, 0xFBE4D5),
    ("Green header", 0x70AD47, 0xE2EFD9),
];
/// Parts of a table that a design can set apart, in the editor's order.
pub const TABLE_PARTS: [&str; 5] = [
    "Header Row",
    "Total Row",
    "Banded Rows",
    "First Column",
    "Last Column",
];

/// The table the caret is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordTableState {
    /// More than one cell is selected.
    pub several: bool,
    /// Which of [`TABLE_PARTS`] show.
    pub parts: [bool; 5],
    /// Place in [`TABLE_DESIGNS`].
    pub design: Option<usize>,
    pub repeats: bool,
}

/// What the Word ribbon shows as chosen beside [`FormatState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordState {
    pub home: HomeState,
    pub numbering: Numbering,
    pub table: Option<WordTableState>,
    pub can_insert_table: bool,
    pub tracking: bool,
    pub review: ReviewState,
    pub mail: MailState,
    pub can_comment: bool,
    /// The caret is in commented text.
    pub in_comment: bool,
    pub can_note: bool,
    /// The format painter holds a format.
    pub painting: bool,
    /// Twips, upright.
    pub paper: (i32, i32),
    pub landscape: bool,
    pub margins: [i32; 4],
    pub layout: LayoutState,
    /// The header or footer being edited.
    pub header: Option<HeaderState>,
    /// There are lines with nothing but a page number.
    pub numbered: bool,
    /// Percent.
    pub zoom: u16,
    /// Whether the list at the caret has numbers.
    pub list: Option<bool>,
    pub numbered_headings: bool,
    /// The paragraph's style, as its place in [`WordCatalog::styles`].
    pub style: Option<usize>,
    pub style_pane: bool,
    /// The list of headings is open.
    pub navigation: bool,
    pub ruler: bool,
    pub grid: bool,
    pub view: TextView,
    /// The window shows two places of the document.
    pub split: bool,
    /// Level of the paragraph in the outline; `None` for text.
    pub outline_level: Option<u8>,
    /// What is under the heading is folded away; `None` with nothing there.
    pub outline_folded: Option<bool>,
    /// Places in the catalog's themes and effects.
    pub whole_theme: Option<usize>,
    pub effects: Option<usize>,
    /// Places in the catalog's theme colours and fonts.
    pub colors: Option<usize>,
    pub fonts: Option<usize>,
    /// Places in the catalog's style sets and paragraph spacings.
    pub style_set: Option<usize>,
    pub para_spacing: Option<usize>,
    /// The colours of the theme.
    pub theme: [u32; 12],
    pub page_color: crate::colors::Paint,
    pub watermark: bool,
    pub page_borders: bool,
    /// The selected picture, shape or text box.
    pub object: Option<WordObjectState>,
    /// The equation that the caret is in.
    pub equation: Option<EquationState>,
    /// The document has a cover page.
    pub cover: bool,
    /// The paragraph can have a large first letter.
    pub can_drop_cap: bool,
    /// It has one: whether that is in the margin.
    pub drop_cap: Option<bool>,
}

/// What the Word ribbon offers beside its fixed commands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WordCatalog {
    pub styles: Vec<WordStyle>,
    pub themes: Vec<WordTheme>,
    pub effects: Vec<ThemeEffects>,
    /// The looks of Fancy Text.
    pub fancy: std::rc::Rc<Vec<FancyPicture>>,
    /// Name and colours: two dark and light pairs, six accents, two for
    /// links.
    pub colors: Vec<(SharedString, [u32; 12])>,
    /// Name, font of headings and font of text.
    pub fonts: Vec<(SharedString, SharedString, SharedString)>,
    /// Looks for all titles and headings.
    pub style_sets: Vec<SharedString>,
    pub para_spacings: Vec<SharedString>,
}

/// Colors, fonts and effects that go together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WordTheme {
    pub name: SharedString,
    pub colors: [u32; 12],
    pub headings: SharedString,
    pub text: SharedString,
}

/// How shapes look that follow the theme.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeEffects {
    pub name: SharedString,
    /// How thick the usual line is, in points.
    pub line: f32,
    /// Of what is lifted most: how far right and down, how soft, all in
    /// points, and how strong, from 0 to 1.
    pub shadow: Option<[f32; 4]>,
}

/// A style with its look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WordStyle {
    pub name: SharedString,
    pub font: SharedString,
    /// Points.
    pub size: f32,
    /// 0xRRGGBB; `None` for automatic.
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Offered in the ribbon, not only in the pane.
    pub in_gallery: bool,
}

impl Default for WordState {
    fn default() -> Self {
        WordState {
            home: HomeState::default(),
            numbering: Numbering::default(),
            table: None,
            can_insert_table: true,
            tracking: false,
            review: ReviewState::default(),
            mail: MailState::default(),
            can_comment: true,
            in_comment: false,
            can_note: true,
            painting: false,
            layout: LayoutState::default(),
            header: None,
            numbered: false,
            paper: (0, 0),
            landscape: false,
            margins: [0; 4],
            zoom: 100,
            list: None,
            numbered_headings: false,
            style: None,
            style_pane: false,
            navigation: false,
            ruler: false,
            grid: false,
            view: TextView::default(),
            split: false,
            outline_level: None,
            outline_folded: None,
            whole_theme: None,
            effects: None,
            colors: None,
            fonts: None,
            object: None,
            equation: None,
            style_set: None,
            para_spacing: None,
            theme: crate::colors::OFFICE,
            page_color: crate::colors::Paint::Clear,
            watermark: false,
            page_borders: false,
            cover: false,
            can_drop_cap: false,
            drop_cap: None,
        }
    }
}

/// Where text sits in the height of a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellVAlign {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// The entries of the spreadsheet ribbon's border list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderChoice {
    None,
    All,
    Outside,
    ThickOutside,
    Top,
    Bottom,
    Left,
    Right,
}

/// Commands only the spreadsheet ribbon has. What it shares with the other
/// ribbons is sent as [`FormatCommand`].
#[derive(Clone, Debug, PartialEq)]
pub enum SheetCommand {
    VAlign(CellVAlign),
    Wrap,
    /// 0xRRGGBB, or `None` for no fill.
    Fill(Option<u32>),
    Borders(BorderChoice),
    /// An Excel format code; empty for General.
    NumberFormat(&'static str),
    Merge(MergeChoice),
    InsertRows,
    InsertColumns,
    DeleteRows,
    DeleteColumns,
    HideRows,
    UnhideRows,
    HideColumns,
    UnhideColumns,
    FitRows,
    /// Keeps what is above and left of the active cell in view.
    FreezeHere,
    FreezeTopRow,
    FreezeFirstColumn,
    Unfreeze,
    /// Sorts the table around the selection by the active column.
    Sort {
        descending: bool,
    },
    /// Shows only the rows with the active cell's value in its column.
    FilterByCell,
    /// Shows every row again and takes the filter away.
    ClearFilter,
    FillDown,
    FillRight,
    /// Opens the dialog that sorts by several columns.
    OpenSort,
    ToggleFilter,
    /// Filters again after cells changed.
    ReapplyFilter,
    Find,
    Replace,
    /// Opens the dialog for a new conditional format.
    NewRule(RuleChoice),
    /// Colours the cells from the lowest to the highest value, 0xRRGGBB.
    ColorScale(&'static [u32]),
    /// 0xRRGGBB
    DataBars(u32),
    /// A set by its name in the file format.
    IconSet(&'static str),
    ManageRules,
    ClearRules {
        whole_sheet: bool,
    },
    /// Opens the list of defined names.
    Names,
    /// Makes a chart of the selected cells.
    InsertChart(ChartChoice),
    /// Opens the dialog that says what the selected cells take.
    Validation,
    /// Opens the note of the active cell, or a new one.
    EditNote,
    DeleteNotes,
    NextNote {
        back: bool,
    },
    Chart(ChartCommand),
    View(SheetViewCommand),
    /// Whole sheets and their tabs.
    Tabs(SheetTabCommand),
    /// Ways to paste, and the format painter.
    Paste(SheetPasteCommand),
    /// Charts, pictures and shapes on the sheet.
    Object(SheetObjectCommand),
    /// Links, symbols, sparklines and protection.
    More(SheetMoreCommand),
    /// Page Layout: paper, margins, print area.
    Page(PageCommand),
    /// The Formulas tab.
    Formula(FormulaCommand),
    /// The Data tab, beside sort, filter and validation.
    Data(DataCommand),
    /// Tables: Format as Table, and the Table tab.
    Table(SheetTableCommand),
    /// Pivot tables, and their tab.
    Pivot(PivotCommand),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartChoice {
    Column,
    Bar,
    Line,
    Pie,
    Scatter,
}

/// What a new conditional format looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleChoice {
    Greater,
    Less,
    Between,
    Equal,
    Text,
    Dates,
    Duplicates,
    Top,
    Bottom,
    AboveAverage,
    BelowAverage,
    Formula,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeChoice {
    Center,
    Across,
    One,
    Unmerge,
}

/// Formatting of the spreadsheet's active cell, for the ribbon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetFormat {
    pub text: FormatState,
    /// `None` when the content decides.
    pub align: Option<ParaAlign>,
    pub v_align: CellVAlign,
    pub wrap: bool,
    /// 0xRRGGBB; `None` for no fill.
    pub fill: Option<u32>,
    /// An Excel format code; empty for General.
    pub number_format: String,
    /// The selected charts, pictures and shapes.
    pub chosen: Option<SheetObject>,
    /// The Selection Pane shows.
    pub object_pane: bool,
    /// The looks of Fancy Text, and that of the selected letters.
    pub fancy: SlideFancyState,
    pub more: SheetMore,
    pub chart: Option<ChartState>,
    pub view: SheetViewState,
    pub tabs: SheetTabState,
    /// Cells are copied, for a choice of what to paste.
    pub copied: bool,
    /// The format painter holds a format.
    pub painting: bool,
    pub formulas: FormulasState,
    pub look: LookState,
    /// The active cell has a note.
    pub note: bool,
    /// The table of the active cell.
    pub table: Option<SheetTable>,
    /// The page setup of the sheet, for the Page Layout tab.
    pub page: PageState,
    /// The pictures of the table styles.
    pub table_styles: StyleTiles,
    /// The pivot table of the active cell, and the pictures of its styles.
    pub pivot: Option<SheetPivot>,
    pub pivot_styles: StyleTiles,
    /// The file has pivot tables.
    pub has_pivots: bool,
}

// File commands, answered by the shell wherever the focus is.
gpui::actions!(file, [New, Open, Save, SaveAs, Print, CloseFile]);

// Keys for the file commands.
gpui::actions!(
    ribbon,
    [
        /// Shows only the names of the tabs, or everything again.
        FoldRibbon,
        /// From the page to the pane at its side, and back.
        OtherPane
    ]
);

pub fn bind_file_keys(cx: &mut gpui::App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("ctrl-n", New, None),
        KeyBinding::new("ctrl-o", Open, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAs, None),
        KeyBinding::new("f12", SaveAs, None),
        KeyBinding::new("ctrl-p", Print, None),
        KeyBinding::new("ctrl-w", CloseFile, None),
        KeyBinding::new("ctrl-f4", CloseFile, None),
        KeyBinding::new("ctrl-f1", FoldRibbon, None),
        KeyBinding::new("f6", OtherPane, None),
    ]);
}

/// What the title strip, ribbon and status bar show about an editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditState {
    pub can_undo: bool,
    pub can_redo: bool,
    /// Cut and Copy have something to take.
    pub has_selection: bool,
    /// Shown in the status bar when known.
    pub words: Option<usize>,
}

/// A shape the Insert buttons of the presentation ribbon add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewShape {
    TextBox,
    Rect,
    RoundRect,
    Ellipse,
    Line,
}

/// A theme built into the slide editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlideTheme {
    pub name: &'static str,
    /// 0xRRGGBB: two for text and background, two more, six accents, links.
    pub colors: [u32; 12],
    /// Of the headings.
    pub font: &'static str,
}

/// Names of the built-in font themes, in the order of the slide editor's.
pub const FONT_THEMES: [&str; 4] = ["Calibri", "Arial", "Cambria and Calibri", "Georgia"];

/// Ways to line shapes up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeAlign {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// The side something comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// How a slide comes in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlideTransition {
    #[default]
    None,
    Fade,
    FadeThroughBlack,
    Push(Side),
    Wipe(Side),
    /// One from a file that the ribbon does not offer.
    Other,
}

/// How a shape comes or goes in the slide show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeEffect {
    Appear,
    Fade,
    Fly(Side),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectStart {
    OnClick,
    WithPrevious,
    AfterPrevious,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCommand {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    DeleteTable,
    HeaderRow,
    BandedRows,
}

/// What the presentation ribbon shows as chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideState {
    pub themes: &'static [SlideTheme],
    /// The built-in theme, colors and fonts the presentation has.
    pub theme: Option<usize>,
    pub colors: Option<usize>,
    pub fonts: Option<usize>,
    /// The slide is left out of the show.
    pub hidden: bool,
    pub transition: SlideTransition,
    /// Milliseconds.
    pub transition_time: u32,
    pub on_click: bool,
    /// Milliseconds after which the show moves on by itself.
    pub after: Option<u32>,
    pub in_table: bool,
    /// The caret is in the text of a shape or cell.
    pub editing: bool,
    pub can_link: bool,
    pub shape_selected: bool,
    pub picture_selected: bool,
    pub cropping: bool,
    /// The format painter holds a format.
    pub painting: bool,
    pub notes: bool,
    pub sorter: bool,
    pub presenter: bool,
    pub grid: bool,
    pub guides: bool,
    pub animation_pane: bool,
    /// The selected shape's effect: its start and length in milliseconds.
    pub animation: Option<(EffectStart, u32)>,
    pub review: SlideReviewState,
    pub insert: SlideInsertState,
    pub fancy: SlideFancyState,
    pub pages: SlidePageState,
    pub view: SlideViewState,
    pub design: SlideDesignState,
    pub change: SlideChangeState,
    pub effect: SlideEffectState,
    pub show: SlideShowState,
    pub object: SlideObjectState,
    pub shape: SlideShapeState,
    pub table: SlideTableState,
    pub chart: SlideChartState,
    pub clip: SlideClipState,
    pub home: SlideHomeState,
}

/// Commands of the presentation ribbon.
#[derive(Clone, Debug, PartialEq)]
pub enum SlideCommand {
    /// Ask for a picture file and fill the selected shapes with it.
    FillPicture,
    /// Ask for a picture file and put it behind the slide.
    BackgroundPicture {
        all: bool,
    },
    Transition(SlideTransition),
    /// Milliseconds.
    TransitionTime(u32),
    AdvanceOnClick(bool),
    /// Milliseconds.
    AdvanceAfter(Option<u32>),
    /// The current slide's transition and timing for every slide.
    TransitionToAll,
    InsertTable {
        rows: usize,
        columns: usize,
    },
    Table(TableCommand),
    /// Header & Footer, fields and symbols.
    Place(InsertCommand),
    Chart(SlideChartCommand),
    /// Videos and sounds.
    Clip(SlideClipCommand),
    /// Comments and checks.
    Review(SlideReviewCommand),
    /// Opens the bar that edits the link of what is selected.
    EditLink,
    Find,
    Replace,
    ToggleNotes,
    ToggleSorter,
    /// Whether the slide show opens the presenter view.
    TogglePresenter,
    ToggleGrid,
    ToggleGuides,
    ToggleCrop,
    /// Takes the format of the selection for the next thing clicked.
    FormatPainter,
    /// Adds an effect to the selected shapes.
    Animate {
        effect: ShapeEffect,
        exit: bool,
    },
    AnimationStart(EffectStart),
    /// Milliseconds.
    AnimationTime(u32),
    RemoveAnimation,
    ToggleAnimationPane,
    /// A new slide from the layout at this index of the list the shell was
    /// given.
    NewSlide(usize),
    /// The layout and the sections of slides.
    Page(SlidePageCommand),
    /// Letters, paragraphs and the box of a text.
    Home(SlideHomeCommand),
    /// Size, turn and words of the selected shape or picture.
    Shape(SlideShapeCommand),
    /// The style, the borders and the cells of the selected table.
    Cells(SlideTableCommand),
    /// How the slides are shown.
    View(SlideViewCommand),
    /// The size of the slides and the variant of the theme.
    Design(SlideDesignCommand),
    /// The slide's transition.
    Change(SlideChangeCommand),
    /// The animations of the selected shapes.
    Effect(SlideEffectCommand),
    /// Custom shows, the set up of the show and its times.
    SlideShow(SlideShowCommand),
    Duplicate,
    Delete,
    /// Hide the current slide from the slide show, or show it again.
    Hide,
    /// Click and drag on the slide to place it, or click for a default size.
    Insert(NewShape),
    /// Ask for a picture file and put it on the slide.
    Picture,
    BringToFront,
    SendToBack,
    /// 0xRRGGBB, or `None` for no fill.
    Fill(Option<u32>),
    /// 0xRRGGBB, or `None` for no outline.
    Outline(Option<u32>),
    /// Fill from one 0xRRGGBB to another, top to bottom.
    Gradient(u32, u32),
    /// Points.
    OutlineWidth(f32),
    /// A dash preset by its name in the file format.
    OutlineDash(&'static str),
    Shadow(bool),
    Group,
    Ungroup,
    AlignShapes(ShapeAlign),
    /// Equal gaps, across or down.
    Distribute {
        across: bool,
    },
    /// 0xRRGGBB behind the slide, or `None` for the layout's background.
    Background {
        color: Option<u32>,
        all: bool,
    },
    BackgroundGradient {
        from: u32,
        to: u32,
        all: bool,
    },
    /// Colors and fonts of the theme at this index of [`SlideState::themes`].
    Theme(usize),
    /// The same without the fonts.
    ThemeColors(usize),
    /// The built-in fonts at this index of [`FONT_THEMES`].
    ThemeFonts(usize),
    /// Full screen from the first slide, or from the current one.
    Show {
        from_current: bool,
    },
}
