//! Editing commands the chrome sends to whichever editor is shown. Editor
//! views handle them; the shell dispatches them from its buttons.

gpui::actions!(
    editor,
    [Undo, Redo, Cut, Copy, Paste, Bold, Italic, Percent, AutoSum]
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

/// Commands only the Word ribbon has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordCommand {
    /// Edit the header or footer of the page the caret is on.
    Header,
    Footer,
    /// Back from a header or footer to the text.
    CloseHeader,
    PageNumber,
    PageCount,
    PageBreak,
    /// Opens the bar over the page that finds text.
    Find,
    Replace,
    /// Opens the bar that edits the link at the caret.
    Link,
    /// Takes the format of the selection for the next text selected.
    FormatPainter,
    InsertTable {
        rows: usize,
        columns: usize,
    },
    Table(WordTable),
    ToggleTracking,
    /// The change at the caret or the changes in the selection.
    Accept,
    Reject,
    AcceptAll,
    RejectAll,
    NextChange,
    PreviousChange,
    NewComment,
    NextComment,
    PreviousComment,
    /// The comment the caret is in.
    DeleteComment,
    Footnote,
    Endnote,
    /// Puts a table of contents at the caret.
    Contents,
    /// Works out again what contents tables and references show.
    UpdateFields,
    /// Twips, upright; `whole` for the whole document instead of the
    /// caret's section.
    Paper {
        size: (i32, i32),
        whole: bool,
    },
    Landscape {
        on: bool,
        whole: bool,
    },
    /// Top, bottom, left and right in twips.
    Margins {
        sides: [i32; 4],
        whole: bool,
    },
    Section(SectionBreak),
    WordCount,
    /// Percent.
    Zoom(u16),
}

/// How the section after a break starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionBreak {
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
}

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
    pub table: Option<WordTableState>,
    pub can_insert_table: bool,
    pub tracking: bool,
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
    /// Percent.
    pub zoom: u16,
}

impl Default for WordState {
    fn default() -> Self {
        WordState {
            table: None,
            can_insert_table: true,
            tracking: false,
            can_comment: true,
            in_comment: false,
            can_note: true,
            painting: false,
            paper: (0, 0),
            landscape: false,
            margins: [0; 4],
            zoom: 100,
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
}

// File commands, answered by the shell wherever the focus is.
gpui::actions!(file, [Open, Save, SaveAs]);

/// Keys for the file commands. Call once at startup.
pub fn bind_file_keys(cx: &mut gpui::App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("ctrl-o", Open, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAs, None),
        KeyBinding::new("f12", SaveAs, None),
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

/// Names of the built-in colour themes, in the order of the slide editor's.
pub const COLOR_THEMES: [&str; 6] = ["Office", "Himal", "Forest", "Sunset", "Slate", "Night"];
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
    pub transition: SlideTransition,
    /// Milliseconds.
    pub transition_time: u32,
    pub on_click: bool,
    /// Milliseconds after which the show moves on by itself.
    pub after: Option<u32>,
    pub in_table: bool,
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
    /// The built-in theme at this index of [`COLOR_THEMES`].
    ThemeColors(usize),
    /// The built-in fonts at this index of [`FONT_THEMES`].
    ThemeFonts(usize),
    /// Full screen from the first slide, or from the current one.
    Show {
        from_current: bool,
    },
}
