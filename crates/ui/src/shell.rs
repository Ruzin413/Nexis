//! The main window: title strip, ribbon, document area, status bar, chat.

use std::path::PathBuf;

use gpui::{
    Action, AnyEntity, AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, FontWeight, Hsla, MouseButton, SharedString, Stateful, Window,
    anchored, deferred, div, prelude::*, px, rgb,
};

use crate::actions::{
    AutoSum, BorderChoice, CellVAlign, Copy, Cut, EditState, FormatCommand, FormatState,
    MergeChoice, NewShape, Open, ParaAlign, Paste, Percent, Redo, Save, SaveAs, SheetCommand,
    SheetFormat, SlideCommand, StyleName, Undo, WordCommand,
};
use crate::chat::{Chat, ChatEvent};
use crate::home::{Home, HomeEvent, RecentRow, RecoveryRow, Start, recent_list};
use crate::icons::icon;
use crate::theme;

mod slides;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Excel,
    Presentation,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Word, Kind::Excel, Kind::Presentation];
}

/// What the shell tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    /// The Word page, the spreadsheet or the presentation is now shown.
    KindChanged(Kind),
    /// A file command for the app to carry out. The shell changes nothing
    /// itself: the app may first ask about unsaved work.
    File(FileCommand),
    /// Formatting for what is shown, from the ribbon.
    Format(FormatCommand),
    /// A command of the presentation ribbon.
    Slides(SlideCommand),
    /// A command only the Word ribbon has.
    Word(WordCommand),
}

/// Fill and outline colours offered for shapes: none, then the standard
/// colours.
pub const SHAPE_COLORS: [(Option<u32>, &str); 10] = [
    (None, "None"),
    (Some(0x4472C4), "Blue"),
    (Some(0xED7D31), "Orange"),
    (Some(0x70AD47), "Green"),
    (Some(0xFFC000), "Gold"),
    (Some(0xC00000), "Dark red"),
    (Some(0x7030A0), "Purple"),
    (Some(0xFFFFFF), "White"),
    (Some(0x7F7F7F), "Grey"),
    (Some(0x000000), "Black"),
];

/// A drop-down list open under a ribbon field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Layout,
    Slides(slides::SlideMenu),
    Fill,
    Outline,
    Font,
    Size,
    Color,
    Highlight,
    Spacing,
    CellFill,
    Borders,
    NumberFormat,
    Merge,
    Cells,
    Freeze,
    SortFilter,
    CellsFill,
}

/// Fill colours offered for cells.
pub const CELL_FILLS: [(Option<u32>, &str); 11] = [
    (None, "No fill"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0xFFF2CC), "Light yellow"),
    (Some(0xFCE4D6), "Light orange"),
    (Some(0xE2EFDA), "Light green"),
    (Some(0xDDEBF7), "Light blue"),
    (Some(0xD9D9D9), "Light grey"),
    (Some(0xFFC000), "Orange"),
    (Some(0x92D050), "Green"),
    (Some(0x00B0F0), "Blue"),
    (Some(0xFF0000), "Red"),
];

const BORDERS: [(BorderChoice, &str); 8] = [
    (BorderChoice::Bottom, "Bottom border"),
    (BorderChoice::Top, "Top border"),
    (BorderChoice::Left, "Left border"),
    (BorderChoice::Right, "Right border"),
    (BorderChoice::None, "No border"),
    (BorderChoice::All, "All borders"),
    (BorderChoice::Outside, "Outside borders"),
    (BorderChoice::ThickOutside, "Thick outside borders"),
];

/// Number formats offered for cells: the code and its name.
pub const NUMBER_FORMATS: [(&str, &str); 11] = [
    ("", "General"),
    ("0", "Whole number"),
    ("0.00", "Number"),
    ("#,##0.00", "Number with commas"),
    ("$#,##0.00", "Currency"),
    ("m/d/yyyy", "Short date"),
    ("dddd, mmmm d, yyyy", "Long date"),
    ("h:mm:ss AM/PM", "Time"),
    ("0.00%", "Percentage"),
    ("0.00E+00", "Scientific"),
    ("@", "Text"),
];

const MERGES: [(SheetCommand, &str); 4] = [
    (SheetCommand::Merge(MergeChoice::Center), "Merge and centre"),
    (SheetCommand::Merge(MergeChoice::Across), "Merge across"),
    (SheetCommand::Merge(MergeChoice::One), "Merge cells"),
    (SheetCommand::Merge(MergeChoice::Unmerge), "Unmerge cells"),
];

const CELLS: [(SheetCommand, &str); 9] = [
    (SheetCommand::InsertRows, "Insert rows above"),
    (SheetCommand::InsertColumns, "Insert columns to the left"),
    (SheetCommand::DeleteRows, "Delete rows"),
    (SheetCommand::DeleteColumns, "Delete columns"),
    (SheetCommand::HideRows, "Hide rows"),
    (SheetCommand::UnhideRows, "Unhide rows"),
    (SheetCommand::HideColumns, "Hide columns"),
    (SheetCommand::UnhideColumns, "Unhide columns"),
    (SheetCommand::FitRows, "Fit row height"),
];

const FREEZES: [(SheetCommand, &str); 4] = [
    (
        SheetCommand::FreezeHere,
        "Freeze above and left of the cell",
    ),
    (SheetCommand::FreezeTopRow, "Freeze top row"),
    (SheetCommand::FreezeFirstColumn, "Freeze first column"),
    (SheetCommand::Unfreeze, "Unfreeze"),
];

const SORTS: [(SheetCommand, &str); 4] = [
    (
        SheetCommand::Sort { descending: false },
        "Sort A to Z, smallest first",
    ),
    (
        SheetCommand::Sort { descending: true },
        "Sort Z to A, largest first",
    ),
    (SheetCommand::FilterByCell, "Show only rows with this value"),
    (SheetCommand::ClearFilter, "Take the filter away"),
];

const FILLS: [(SheetCommand, &str); 2] = [
    (SheetCommand::FillDown, "Fill down"),
    (SheetCommand::FillRight, "Fill right"),
];

/// Fonts offered in the Word ribbon.
pub const FONTS: [&str; 6] = [
    "Calibri",
    "Carlito",
    "Arial",
    "Times New Roman",
    "Cambria",
    "Noto Sans Devanagari",
];
/// Font sizes offered in the Word ribbon, in points.
pub const SIZES: [f32; 16] = [
    8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0, 72.0, 96.0,
];
/// Font colours: automatic, then Word's standard colours.
pub const COLORS: [(Option<u32>, &str); 9] = [
    (None, "Automatic"),
    (Some(0xC00000), "Dark red"),
    (Some(0xFF0000), "Red"),
    (Some(0xFFC000), "Orange"),
    (Some(0x00B050), "Green"),
    (Some(0x0070C0), "Blue"),
    (Some(0x002060), "Dark blue"),
    (Some(0x7030A0), "Purple"),
    (Some(0x7F7F7F), "Grey"),
];
/// Highlight colours, as Word's highlight palette has them.
pub const HIGHLIGHTS: [(Option<u32>, &str); 6] = [
    (None, "No colour"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0x00FF00), "Bright green"),
    (Some(0x00FFFF), "Turquoise"),
    (Some(0xFF00FF), "Pink"),
    (Some(0xC0C0C0), "Grey"),
];
pub const SPACINGS: [f32; 4] = [1.0, 1.15, 1.5, 2.0];
/// Paragraph spacing choices: label, points before, points after.
pub const PARA_SPACINGS: [(&str, f32, f32); 3] = [
    ("No space between paragraphs", 0.0, 0.0),
    ("8 pt after paragraphs", 0.0, 8.0),
    ("12 pt before, 8 pt after", 12.0, 8.0),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileCommand {
    /// A new, empty document of this kind.
    New(Kind),
    /// Ask for a file to open.
    Open,
    /// Open this file: from the recent list, a drop or the command line.
    OpenPath(PathBuf),
    RemoveRecent(PathBuf),
    Save,
    SaveAs,
    /// Write the document or the slides to a PDF file.
    SavePdf,
    /// Close what is open and show the start page.
    Home,
    /// Restore the recovered work with this id.
    Restore(usize),
    DiscardRecovery(usize),
}

const TABS: [&str; 6] = ["File", "Home", "Insert", "Layout", "Review", "View"];
const ROWS: u32 = 40;
const COLS: u32 = 20;
/// Opacity of buttons that do nothing yet.
const DISABLED: f32 = 0.4;

/// An editor view placed in the window by the app.
#[derive(Default)]
struct Pane {
    view: Option<AnyView>,
    focus: Option<FocusHandle>,
    /// `None` until the editor reports it; buttons stay enabled meanwhile.
    state: Option<EditState>,
    /// Left side of the status bar, when the editor provides it.
    status: Option<String>,
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct Shell {
    /// `Some` while the start page is shown.
    home: Option<Entity<Home>>,
    /// The settings are open beside the start page.
    home_settings: bool,
    kind: Kind,
    tab: usize,
    chat_open: bool,
    chat: Entity<Chat>,
    cell: (u32, u32),
    focus: FocusHandle,
    /// Replaces the placeholder page once the document view is connected.
    document: Pane,
    /// Replaces the placeholder grid once the spreadsheet view is connected.
    sheet: Pane,
    /// App objects that live as long as the window.
    kept: Vec<AnyEntity>,
    /// The spreadsheet's name and whether it has unsaved changes.
    sheet_title: SharedString,
    sheet_modified: bool,
    recent: Vec<RecentRow>,
    recoveries: Vec<RecoveryRow>,
    /// Shown over everything while the app works, such as "Opening...".
    busy: Option<SharedString>,
    /// A message at the top of the window until dismissed.
    notice: Option<SharedString>,
    /// Formatting at the Word page's caret.
    format: FormatState,
    /// Formatting of the spreadsheet's active cell.
    sheet_format: SheetFormat,
    /// The ribbon's open drop-down list.
    menu: Option<Menu>,
    /// The Word document's name and whether it has unsaved changes.
    document_title: SharedString,
    document_modified: bool,
    /// The presentation view, once connected.
    slides: Pane,
    slides_title: SharedString,
    slides_modified: bool,
    /// Names of the layouts a new slide can take.
    layouts: Vec<SharedString>,
}

impl Shell {
    /// Opens on the start page unless `kind` says what to edit.
    pub fn new(kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chat = cx.new(Chat::new);
        cx.subscribe_in(&chat, window, |this, _, event, window, cx| {
            if let ChatEvent::Close = event {
                if this.home.is_some() {
                    this.close_home_settings(window, cx);
                } else {
                    this.chat_open = false;
                }
                cx.notify();
            }
        })
        .detach();
        // The start page has no conversation: going back closes the panel.
        cx.observe_in(&chat, window, |this, chat, window, cx| {
            if this.home_settings && !chat.read(cx).in_settings() {
                this.close_home_settings(window, cx);
            }
        })
        .detach();
        window.focus(&chat.focus_handle(cx), cx);
        let mut shell = Self {
            home: None,
            home_settings: false,
            kind: Kind::Word,
            tab: 1,
            chat_open: true,
            chat,
            cell: (0, 0),
            focus: cx.focus_handle(),
            document: Pane::default(),
            sheet: Pane::default(),
            kept: Vec::new(),
            sheet_title: "Book1".into(),
            sheet_modified: false,
            recent: Vec::new(),
            recoveries: Vec::new(),
            busy: None,
            notice: None,
            format: FormatState::default(),
            sheet_format: SheetFormat::default(),
            menu: None,
            document_title: "Document1".into(),
            document_modified: false,
            slides: Pane::default(),
            slides_title: "Presentation1".into(),
            slides_modified: false,
            layouts: Vec::new(),
        };
        match kind {
            Some(kind) => shell.set_kind(kind, cx),
            None => shell.show_home(window, cx),
        }
        shell
    }

    /// Shows the start page. The app calls this once what was open is
    /// closed; the Home button only asks for it with [`FileCommand::Home`].
    pub fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = cx.new(Home::new);
        home.update(cx, |home, cx| {
            home.set_lists(self.recent.clone(), self.recoveries.clone(), cx)
        });
        cx.subscribe_in(&home, window, |this, _, event: &HomeEvent, window, cx| {
            let command = match event {
                HomeEvent::Start(start) => return this.start(start, window, cx),
                HomeEvent::Open => FileCommand::Open,
                HomeEvent::OpenRecent(path) => FileCommand::OpenPath(PathBuf::from(path.as_ref())),
                HomeEvent::RemoveRecent(path) => {
                    FileCommand::RemoveRecent(PathBuf::from(path.as_ref()))
                }
                HomeEvent::Restore(id) => FileCommand::Restore(*id),
                HomeEvent::DiscardRecovery(id) => FileCommand::DiscardRecovery(*id),
                HomeEvent::Settings => return this.toggle_home_settings(window, cx),
            };
            cx.emit(ShellEvent::File(command));
        })
        .detach();
        window.focus(&home.focus_handle(cx), cx);
        self.home = Some(home);
        self.tab = 1;
        cx.notify();
    }

    fn toggle_home_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.home_settings {
            return self.close_home_settings(window, cx);
        }
        self.home_settings = true;
        self.chat
            .update(cx, |chat, cx| chat.open_settings(window, cx));
        cx.notify();
    }

    fn close_home_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home_settings = false;
        self.chat.update(cx, |chat, cx| chat.leave_settings(cx));
        if let Some(home) = &self.home {
            window.focus(&home.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn start(&mut self, start: &Start, window: &mut Window, cx: &mut Context<Self>) {
        self.show_editor(start.kind, window, cx);
        // A typed request goes on in the chat; a new file starts typing.
        if start.request.is_some() || !self.focus_editor(window, cx) {
            window.focus(&self.chat.focus_handle(cx), cx);
        }
        self.chat.update(cx, |chat, cx| {
            chat.new_chat(cx);
            if let Some(request) = &start.request {
                chat.send(request, cx);
            }
        });
    }

    /// Leaves the start page or the File page for the Word page or the
    /// spreadsheet.
    pub fn show_editor(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let was_home = self.home.take().is_some();
        self.tab = 1;
        if was_home {
            self.chat_open = true;
            self.home_settings = false;
            self.chat.update(cx, |chat, cx| chat.leave_settings(cx));
        }
        self.set_kind(kind, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub fn is_home(&self) -> bool {
        self.home.is_some()
    }

    /// The spreadsheet's name for the title strip, with a mark when it has
    /// unsaved changes.
    pub fn set_sheet_title(&mut self, title: SharedString, modified: bool, cx: &mut Context<Self>) {
        if self.sheet_title != title || self.sheet_modified != modified {
            self.sheet_title = title;
            self.sheet_modified = modified;
            self.update_chat_document(cx);
            cx.notify();
        }
    }

    /// The title strip's text for what is shown, as the window title uses
    /// it too.
    pub fn title(&self) -> String {
        if self.home.is_some() {
            return String::new();
        }
        match self.kind {
            Kind::Word if self.document_modified => format!("{} •", self.document_title),
            Kind::Word => self.document_title.to_string(),
            Kind::Excel if self.sheet_modified => format!("{} •", self.sheet_title),
            Kind::Excel => self.sheet_title.to_string(),
            Kind::Presentation if self.slides_modified => format!("{} •", self.slides_title),
            Kind::Presentation => self.slides_title.to_string(),
        }
    }

    /// The presentation: the view fills the area under the ribbon.
    pub fn set_slides(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.slides.view = Some(view);
        cx.notify();
    }

    pub fn set_slides_focus(&mut self, focus: FocusHandle) {
        self.slides.focus = Some(focus);
    }

    pub fn set_slides_state(&mut self, state: EditState, cx: &mut Context<Self>) {
        if self.slides.state != Some(state) {
            self.slides.state = Some(state);
            cx.notify();
        }
    }

    /// "Slide 2 of 8".
    pub fn set_slides_status(&mut self, status: String, cx: &mut Context<Self>) {
        if self.slides.status.as_ref() != Some(&status) {
            self.slides.status = Some(status);
            cx.notify();
        }
    }

    /// The presentation's name for the title strip, with a mark when it has
    /// unsaved changes.
    pub fn set_slides_title(
        &mut self,
        title: SharedString,
        modified: bool,
        cx: &mut Context<Self>,
    ) {
        if self.slides_title != title || self.slides_modified != modified {
            self.slides_title = title;
            self.slides_modified = modified;
            self.update_chat_document(cx);
            cx.notify();
        }
    }

    /// The layouts the New slide list offers.
    pub fn set_slide_layouts(&mut self, layouts: Vec<SharedString>, cx: &mut Context<Self>) {
        if self.layouts != layouts {
            self.layouts = layouts;
            cx.notify();
        }
    }

    /// Formatting at the caret: the Word page's or the presentation's,
    /// whichever reports it.
    pub fn set_format(&mut self, format: FormatState, cx: &mut Context<Self>) {
        self.set_document_format(format, cx);
    }

    pub fn set_recent(&mut self, recent: Vec<RecentRow>, cx: &mut Context<Self>) {
        self.recent = recent;
        self.update_home(cx);
    }

    pub fn set_recoveries(&mut self, rows: Vec<RecoveryRow>, cx: &mut Context<Self>) {
        self.recoveries = rows;
        self.update_home(cx);
    }

    fn update_home(&mut self, cx: &mut Context<Self>) {
        if let Some(home) = &self.home {
            let (recent, recoveries) = (self.recent.clone(), self.recoveries.clone());
            home.update(cx, |home, cx| home.set_lists(recent, recoveries, cx));
        }
        cx.notify();
    }

    /// Covers the window with a message, such as "Opening Budget.xlsx...",
    /// or removes it.
    pub fn set_busy(&mut self, busy: Option<SharedString>, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    pub fn set_notice(&mut self, notice: Option<SharedString>, cx: &mut Context<Self>) {
        self.notice = notice;
        cx.notify();
    }

    fn file(&self, command: FileCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |_, _, _, cx| cx.emit(ShellEvent::File(command.clone()))))
    }

    /// The chat panel, for the app to fill and to answer.
    pub fn chat(&self) -> Entity<Chat> {
        self.chat.clone()
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Keeps an app object alive until the window closes.
    pub fn keep(&mut self, entity: AnyEntity) {
        self.kept.push(entity);
    }

    /// The Word page: the view fills the area under the ribbon and draws
    /// its own page and scrolling.
    pub fn set_document(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.document.view = Some(view);
        cx.notify();
    }

    /// Where the document view takes keys. Buttons send it the actions in
    /// [`crate::actions`].
    pub fn set_document_focus(&mut self, focus: FocusHandle) {
        self.document.focus = Some(focus);
    }

    /// The Word document's name for the title strip, with a mark when it
    /// has unsaved changes.
    pub fn set_document_title(
        &mut self,
        title: SharedString,
        modified: bool,
        cx: &mut Context<Self>,
    ) {
        if self.document_title != title || self.document_modified != modified {
            self.document_title = title;
            self.document_modified = modified;
            self.update_chat_document(cx);
            cx.notify();
        }
    }

    /// Formatting at the Word page's caret, for the ribbon.
    pub fn set_document_format(&mut self, format: FormatState, cx: &mut Context<Self>) {
        if self.format != format {
            self.format = format;
            cx.notify();
        }
    }

    /// Left side of the status bar on the Word page, such as "Page 2 of 5".
    pub fn set_document_status(&mut self, status: String, cx: &mut Context<Self>) {
        if self.document.status.as_ref() != Some(&status) {
            self.document.status = Some(status);
            cx.notify();
        }
    }

    pub fn set_document_state(&mut self, state: EditState, cx: &mut Context<Self>) {
        if self.document.state != Some(state) {
            self.document.state = Some(state);
            cx.notify();
        }
    }

    /// The spreadsheet: the view fills the area under the ribbon.
    pub fn set_sheet(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.sheet.view = Some(view);
        cx.notify();
    }

    pub fn set_sheet_focus(&mut self, focus: FocusHandle) {
        self.sheet.focus = Some(focus);
    }

    pub fn set_sheet_state(&mut self, state: EditState, cx: &mut Context<Self>) {
        if self.sheet.state != Some(state) {
            self.sheet.state = Some(state);
            cx.notify();
        }
    }

    /// Formatting of the active cell, for the ribbon.
    pub fn set_sheet_format(&mut self, format: SheetFormat, cx: &mut Context<Self>) {
        if self.sheet_format != format {
            self.sheet_format = format;
            cx.notify();
        }
    }

    /// The formatting the ribbon now shows.
    fn text_format(&self) -> &FormatState {
        match self.kind {
            Kind::Excel => &self.sheet_format.text,
            Kind::Word | Kind::Presentation => &self.format,
        }
    }

    pub fn set_sheet_status(&mut self, status: String, cx: &mut Context<Self>) {
        if self.sheet.status.as_ref() != Some(&status) {
            self.sheet.status = Some(status);
            cx.notify();
        }
    }

    /// Focus the document or sheet now shown. False if it has no focus
    /// handle or the start page is shown.
    pub fn focus_editor(&self, window: &mut Window, cx: &mut App) -> bool {
        match (&self.home, &self.pane().focus) {
            (None, Some(focus)) => {
                window.focus(focus, cx);
                true
            }
            _ => false,
        }
    }

    fn pane(&self) -> &Pane {
        match self.kind {
            Kind::Word => &self.document,
            Kind::Excel => &self.sheet,
            Kind::Presentation => &self.slides,
        }
    }

    /// A click handler that focuses the current editor and sends it
    /// `action`, or `None` if there is no editor or `enabled` says no.
    fn send(&self, action: impl Action, enabled: impl Fn(EditState) -> bool) -> Option<Click> {
        let pane = self.pane();
        let focus = pane.focus.clone()?;
        if !pane.state.is_none_or(enabled) {
            return None;
        }
        Some(Box::new(move |_, window, cx| {
            window.focus(&focus, cx);
            focus.dispatch_action(&action, window, cx);
        }))
    }

    fn set_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.update_chat_document(cx);
        cx.emit(ShellEvent::KindChanged(kind));
        cx.notify();
    }

    /// Tells the chat which document it is about.
    fn update_chat_document(&mut self, cx: &mut Context<Self>) {
        let (name, suggestions) = match self.kind {
            Kind::Word => (
                self.document_title.clone(),
                [
                    "Summarise this document",
                    "What are the main points?",
                    "Make the selected text shorter",
                ],
            ),
            Kind::Excel => (
                self.sheet_title.clone(),
                [
                    "Explain this formula",
                    "Add a totals row",
                    "Find numbers that disagree",
                ],
            ),
            Kind::Presentation => (
                self.slides_title.clone(),
                [
                    "Summarise these slides",
                    "Which slide is the most crowded?",
                    "Suggest a better title for each slide",
                ],
            ),
        };
        self.chat.update(cx, |chat, cx| {
            chat.set_document(name, suggestions, true, cx)
        });
    }

    fn accent(&self) -> u32 {
        match self.kind {
            Kind::Word => theme::WORD,
            Kind::Excel => theme::EXCEL,
            Kind::Presentation => theme::POWERPOINT,
        }
    }

    fn title_strip(&self, cx: &mut Context<Self>) -> Div {
        let white = gpui::white().opacity(0.2);
        let on_accent = |id: &'static str, name: &str| {
            div()
                .id(id)
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(white))
                .child(icon(name, 16., theme::SURFACE))
        };
        let command = |id: &'static str, name: &str, click: Option<Click>| {
            enable(
                div()
                    .id(id)
                    .p_1()
                    .rounded_md()
                    .child(icon(name, 16., theme::SURFACE)),
                click,
                white,
            )
        };
        let mode = |id: &'static str, label: &'static str, name: &str, kind: Kind| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .cursor_pointer()
                .when(self.kind == kind, |d| d.bg(gpui::white().opacity(0.25)))
                .hover(|s| s.bg(gpui::white().opacity(0.2)))
                .child(icon(name, 14., theme::SURFACE))
                .child(label)
        };
        let word = mode("word", "Word", "file-text", Kind::Word).on_click(cx.listener(
            |this, _, window, cx| {
                this.set_kind(Kind::Word, cx);
                this.focus_editor(window, cx);
            },
        ));
        let excel = mode("excel", "Excel", "sheet", Kind::Excel).on_click(cx.listener(
            |this, _, window, cx| {
                this.set_kind(Kind::Excel, cx);
                this.focus_editor(window, cx);
            },
        ));
        let powerpoint = mode(
            "powerpoint",
            "PowerPoint",
            "presentation",
            Kind::Presentation,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.set_kind(Kind::Presentation, cx);
            this.focus_editor(window, cx);
        }));
        let toggle =
            on_accent("toggle-chat", "panel-right").on_click(cx.listener(|this, _, window, cx| {
                this.chat_open = !this.chat_open;
                if this.chat_open {
                    window.focus(&this.chat.focus_handle(cx), cx);
                }
                cx.notify();
            }));
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(40.))
            .px_3()
            .bg(rgb(self.accent()))
            .text_color(rgb(theme::SURFACE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(on_accent("home", "house").on_click(self.file(FileCommand::Home, cx)))
                    .child(command(
                        "save",
                        "save",
                        Some(self.file(FileCommand::Save, cx)),
                    ))
                    .child(command("undo", "undo-2", self.send(Undo, |s| s.can_undo)))
                    .child(command("redo", "redo-2", self.send(Redo, |s| s.can_redo))),
            )
            .child(self.title())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(word)
                    .child(excel)
                    .child(powerpoint)
                    .child(div().w_2())
                    .child(toggle),
            )
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let accent = self.accent();
        div()
            .flex()
            .flex_none()
            .px_2()
            .bg(rgb(theme::RIBBON))
            .children(TABS.iter().enumerate().map(|(i, name)| {
                let name = match (self.kind, *name) {
                    (Kind::Excel, "Layout") => "Formulas",
                    (Kind::Presentation, "Layout") => "Design",
                    (_, name) => name,
                };
                let active = i == self.tab;
                div()
                    .id(("tab", i))
                    .px_3()
                    .pt_1p5()
                    .pb_1()
                    .border_b_2()
                    .border_color(rgb(if active { accent } else { theme::RIBBON }))
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = i;
                        cx.notify();
                    }))
            }))
    }

    fn format(&self, command: FormatCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Format(command.clone()));
            cx.notify();
        }))
    }

    fn sheet_command(&self, command: SheetCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(command.clone());
            cx.notify();
        }))
    }

    fn toggle_menu(&self, menu: Menu, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = if this.menu == Some(menu) {
                None
            } else {
                Some(menu)
            };
            cx.notify();
        }))
    }

    /// The drop-down list `menu`, when it is the open one.
    fn menu_list(&self, menu: Menu, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.menu != Some(menu) {
            return None;
        }
        let mut entry = |id: usize,
                         label: String,
                         chosen: bool,
                         command: FormatCommand,
                         swatch: Option<Option<u32>>| {
            enable(
                div()
                    .id(("menu-entry", id))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(chosen, |d| d.bg(rgb(theme::HOVER)))
                    .children(swatch.map(|c| {
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(rgb(c.unwrap_or(theme::SURFACE)))
                    }))
                    .child(label),
                Some(self.format(command, cx)),
                rgb(theme::HOVER),
            )
        };
        let f = self.text_format();
        let entries: Vec<Stateful<Div>> =
            match menu {
                Menu::Font => FONTS
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        entry(
                            i,
                            name.to_string(),
                            f.font.as_deref() == Some(*name),
                            FormatCommand::Font(name.to_string()),
                            None,
                        )
                    })
                    .collect(),
                Menu::Size => SIZES
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        entry(
                            i,
                            size_label(*s),
                            f.size == Some(*s),
                            FormatCommand::Size(*s),
                            None,
                        )
                    })
                    .collect(),
                Menu::Color => COLORS
                    .iter()
                    .enumerate()
                    .map(|(i, (c, name))| {
                        entry(
                            i,
                            name.to_string(),
                            f.color == *c,
                            FormatCommand::Color(*c),
                            Some(*c),
                        )
                    })
                    .collect(),
                Menu::Highlight => HIGHLIGHTS
                    .iter()
                    .enumerate()
                    .map(|(i, (c, name))| {
                        entry(
                            i,
                            name.to_string(),
                            false,
                            FormatCommand::Highlight(*c),
                            Some(*c),
                        )
                    })
                    .collect(),
                Menu::Spacing => SPACINGS
                    .iter()
                    .map(|l| (format!("Line spacing {l}"), FormatCommand::LineSpacing(*l)))
                    .chain(PARA_SPACINGS.iter().map(|(label, b, a)| {
                        (label.to_string(), FormatCommand::ParaSpacing(*b, *a))
                    }))
                    .enumerate()
                    .map(|(i, (label, command))| entry(i, label, false, command, None))
                    .collect(),
                Menu::Layout | Menu::Fill | Menu::Outline => self.slide_entries(menu, cx),
                Menu::Slides(m) => self.slide_menu_entries(m, cx),
                Menu::CellFill
                | Menu::Borders
                | Menu::NumberFormat
                | Menu::Merge
                | Menu::Cells
                | Menu::Freeze
                | Menu::SortFilter
                | Menu::CellsFill => self.sheet_entries(menu, cx),
            };
        let list = div()
            .id("ribbon-menu")
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(140.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .p_1()
            .mt_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_md()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .children(entries);
        Some(deferred(anchored().snap_to_window().child(list)).with_priority(1))
    }

    /// A field that opens a drop-down list.
    fn picker(
        &self,
        id: &'static str,
        value: String,
        width: f32,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> Div {
        column()
            .child(enable(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_between()
                    .w(px(width))
                    .px_1p5()
                    .py_0p5()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded_sm()
                    .bg(rgb(theme::SURFACE))
                    .child(div().overflow_hidden().whitespace_nowrap().child(value))
                    .child(icon("chevron-down", 12., theme::MUTED)),
                Some(self.toggle_menu(menu, cx)),
                rgb(theme::HOVER),
            ))
            .children(self.menu_list(menu, cx))
    }

    /// A formatting button that shows whether its format is on.
    fn format_button(
        &self,
        id: &'static str,
        name: &str,
        on: bool,
        command: FormatCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        tool_button(id, name, Some(self.format(command, cx)))
            .when(on, |d| d.bg(rgb(theme::PRESSED)))
    }

    /// A button with a drop-down list beside it.
    fn menu_button(&self, id: &'static str, name: &str, menu: Menu, cx: &mut Context<Self>) -> Div {
        column()
            .child(tool_button(id, name, Some(self.toggle_menu(menu, cx))))
            .children(self.menu_list(menu, cx))
    }

    /// A named button that opens a drop-down list.
    fn menu_labelled(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> Div {
        column()
            .child(labelled(id, name, label, Some(self.toggle_menu(menu, cx))))
            .children(self.menu_list(menu, cx))
    }

    fn sheet_entries(&self, menu: Menu, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let entry = |id: usize, chosen: bool, swatch: Option<Option<u32>>, label: &'static str| {
            div()
                .id(("sheet-menu-entry", id))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .when(chosen, |d| d.bg(rgb(theme::HOVER)))
                .children(swatch.map(|c| {
                    div()
                        .size(px(14.))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(c.unwrap_or(theme::SURFACE)))
                }))
                .child(label)
        };
        let plain = |list: &[(SheetCommand, &'static str)]| {
            list.iter()
                .enumerate()
                .map(|(i, (command, name))| (entry(i, false, None, name), command.clone()))
                .collect()
        };
        let list: Vec<(Stateful<Div>, SheetCommand)> = match menu {
            Menu::NumberFormat => NUMBER_FORMATS
                .iter()
                .enumerate()
                .map(|(i, (code, name))| {
                    let chosen = number_format_name(&self.sheet_format.number_format) == *name;
                    (
                        entry(i, chosen, None, name),
                        SheetCommand::NumberFormat(code),
                    )
                })
                .collect(),
            Menu::Merge => plain(&MERGES),
            Menu::Cells => plain(&CELLS),
            Menu::Freeze => plain(&FREEZES),
            Menu::SortFilter => plain(&SORTS),
            Menu::CellsFill => plain(&FILLS),
            Menu::CellFill => CELL_FILLS
                .iter()
                .enumerate()
                .map(|(i, (c, name))| {
                    let chosen = self.sheet_format.fill == *c;
                    (entry(i, chosen, Some(*c), name), SheetCommand::Fill(*c))
                })
                .collect(),
            Menu::Borders => BORDERS
                .iter()
                .enumerate()
                .map(|(i, (b, name))| (entry(i, false, None, name), SheetCommand::Borders(*b)))
                .collect(),
            _ => Vec::new(),
        };
        list.into_iter()
            .map(|(row, command)| {
                let click = self.sheet_command(command, cx);
                enable(row, Some(click), rgb(theme::HOVER))
            })
            .collect()
    }

    fn sheet_alignment_group(&self, cx: &mut Context<Self>) -> Div {
        let f = self.sheet_format.clone();
        let vertical = |id, name, v: CellVAlign, cx: &mut Context<Self>| {
            let click = self.sheet_command(SheetCommand::VAlign(v), cx);
            tool_button(id, name, Some(click)).when(f.v_align == v, |d| d.bg(rgb(theme::PRESSED)))
        };
        let align = |id, name, a: ParaAlign, cx: &mut Context<Self>| {
            self.format_button(id, name, f.align == Some(a), FormatCommand::Align(a), cx)
        };
        let wrap = self.sheet_command(SheetCommand::Wrap, cx);
        group(
            "Alignment",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(vertical("top", "align-top", CellVAlign::Top, cx))
                        .child(vertical("middle", "align-middle", CellVAlign::Middle, cx))
                        .child(vertical("bottom", "align-bottom", CellVAlign::Bottom, cx))
                        .child(
                            tool_button("wrap", "wrap-text", Some(wrap))
                                .when(f.wrap, |d| d.bg(rgb(theme::PRESSED))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(align("left", "align-left", ParaAlign::Left, cx))
                        .child(align("center", "align-center", ParaAlign::Center, cx))
                        .child(align("right", "align-right", ParaAlign::Right, cx)),
                ),
        )
    }

    /// The font group of all three ribbons.
    fn word_font_group(&self, cx: &mut Context<Self>) -> Div {
        use FormatCommand as F;
        let f = self.text_format().clone();
        let excel = self.kind == Kind::Excel;
        group(
            "Font",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(self.picker(
                            "font",
                            f.font.clone().unwrap_or_default(),
                            130.,
                            Menu::Font,
                            cx,
                        ))
                        .child(self.picker(
                            "size",
                            f.size.map(size_label).unwrap_or_default(),
                            52.,
                            Menu::Size,
                            cx,
                        ))
                        .child(tool_button(
                            "grow",
                            "font-grow",
                            Some(self.format(F::Grow(true), cx)),
                        ))
                        .child(tool_button(
                            "shrink",
                            "font-shrink",
                            Some(self.format(F::Grow(false), cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(self.format_button("bold", "bold", f.bold, F::Bold, cx))
                        .child(self.format_button("italic", "italic", f.italic, F::Italic, cx))
                        .child(self.format_button(
                            "underline",
                            "underline",
                            f.underline,
                            F::Underline,
                            cx,
                        ))
                        .child(self.format_button(
                            "strike",
                            "strikethrough",
                            f.strike,
                            F::Strike,
                            cx,
                        ))
                        .when(excel, |d| {
                            d.child(self.menu_button("borders", "borders", Menu::Borders, cx))
                                .child(self.menu_button("fill", "paint-bucket", Menu::CellFill, cx))
                        })
                        .when(!excel, |d| {
                            d.child(self.menu_button(
                                "highlight",
                                "highlighter",
                                Menu::Highlight,
                                cx,
                            ))
                        })
                        .child(self.menu_button("color", "font-color", Menu::Color, cx)),
                ),
        )
    }

    fn word_paragraph_group(&self, cx: &mut Context<Self>) -> Div {
        use FormatCommand as F;
        let f = self.format.clone();
        let align = |this: &Self, id, name, a: ParaAlign, cx: &mut Context<Self>| {
            this.format_button(id, name, f.align == a, F::Align(a), cx)
        };
        group(
            "Paragraph",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(self.format_button("bullets", "list", f.bullets, F::Bullets, cx))
                        .child(self.format_button(
                            "numbers",
                            "list-ordered",
                            f.numbers,
                            F::Numbers,
                            cx,
                        ))
                        .child(tool_button(
                            "outdent",
                            "indent-less",
                            Some(self.format(F::Indent(false), cx)),
                        ))
                        .child(tool_button(
                            "indent",
                            "indent-more",
                            Some(self.format(F::Indent(true), cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(align(self, "left", "align-left", ParaAlign::Left, cx))
                        .child(align(self, "center", "align-center", ParaAlign::Center, cx))
                        .child(align(self, "right", "align-right", ParaAlign::Right, cx))
                        .child(align(
                            self,
                            "justify",
                            "align-justify",
                            ParaAlign::Justify,
                            cx,
                        ))
                        .child(self.menu_button("spacing", "line-spacing", Menu::Spacing, cx)),
                ),
        )
    }

    fn word_insert_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let send = |command: WordCommand, cx: &mut Context<Self>| -> Option<Click> {
            Some(Box::new(cx.listener(move |_, _, _, cx| {
                cx.emit(ShellEvent::Word(command));
            })))
        };
        bar.child(group(
            "Pages",
            big(
                "page-break",
                "file-text",
                "Page Break",
                send(WordCommand::PageBreak, cx),
            ),
        ))
        .child(group(
            "Header & Footer",
            div()
                .flex()
                .gap_1()
                .child(big(
                    "header",
                    "align-top",
                    "Header",
                    send(WordCommand::Header, cx),
                ))
                .child(big(
                    "footer",
                    "align-bottom",
                    "Footer",
                    send(WordCommand::Footer, cx),
                ))
                .child(
                    column()
                        .gap_0p5()
                        .child(labelled(
                            "page-number",
                            "list-ordered",
                            "Page Number",
                            send(WordCommand::PageNumber, cx),
                        ))
                        .child(labelled(
                            "page-count",
                            "copy",
                            "Number of Pages",
                            send(WordCommand::PageCount, cx),
                        ))
                        .child(labelled(
                            "close-header",
                            "check",
                            "Back to Text",
                            send(WordCommand::CloseHeader, cx),
                        )),
                ),
        ))
    }

    fn word_styles_group(&self, cx: &mut Context<Self>) -> Div {
        let current = self.format.style.clone().unwrap_or_default().to_lowercase();
        let card = |this: &Self,
                    id,
                    label: &'static str,
                    size,
                    color,
                    style: StyleName,
                    names: &[&str],
                    cx: &mut Context<Self>| {
            let active = names.contains(&current.as_str());
            style_card(id, label, size, color, active)
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(this.format(FormatCommand::Style(style), cx))
        };
        group(
            "Styles",
            div()
                .flex()
                .gap_1()
                .child(card(
                    self,
                    "normal",
                    "Normal",
                    13.,
                    theme::TEXT,
                    StyleName::Normal,
                    &["normal"],
                    cx,
                ))
                .child(card(
                    self,
                    "h1",
                    "Heading 1",
                    17.,
                    theme::WORD,
                    StyleName::Heading1,
                    &["heading 1"],
                    cx,
                ))
                .child(card(
                    self,
                    "h2",
                    "Heading 2",
                    15.,
                    theme::WORD,
                    StyleName::Heading2,
                    &["heading 2"],
                    cx,
                ))
                .child(card(
                    self,
                    "title",
                    "Title",
                    19.,
                    theme::TEXT,
                    StyleName::Title,
                    &["title"],
                    cx,
                )),
        )
    }

    fn ribbon(&self, cx: &mut Context<Self>) -> Div {
        let bar = div()
            .flex()
            .flex_none()
            .h(px(92.))
            .px_2()
            .py_1()
            .bg(rgb(theme::RIBBON))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .overflow_hidden();
        if self.kind == Kind::Presentation && self.tab == slides::DESIGN_TAB {
            return self.design_ribbon(bar, cx);
        }
        if self.kind == Kind::Word && self.tab == 2 {
            return self.word_insert_ribbon(bar, cx);
        }
        if self.tab != 1 {
            return bar
                .items_center()
                .text_color(rgb(theme::MUTED))
                .child("Nothing here yet. The Home tab shows the layout.");
        }
        let clipboard = group(
            "Clipboard",
            div()
                .flex()
                .gap_1()
                .child(big(
                    "paste",
                    "clipboard-paste",
                    "Paste",
                    self.send(Paste, |_| true),
                ))
                .child(
                    column()
                        .gap_0p5()
                        .child(labelled(
                            "cut",
                            "scissors",
                            "Cut",
                            self.send(Cut, |s| s.has_selection),
                        ))
                        .child(labelled(
                            "copy",
                            "copy",
                            "Copy",
                            self.send(Copy, |s| s.has_selection),
                        )),
                ),
        );
        let bar = bar.child(clipboard);
        match self.kind {
            Kind::Word => bar
                .child(self.word_font_group(cx))
                .child(self.word_paragraph_group(cx))
                .child(self.word_styles_group(cx))
                .child(group("Editing", labelled("find", "search", "Find", None))),
            Kind::Excel => bar
                .child(self.word_font_group(cx))
                .child(self.sheet_alignment_group(cx))
                .child(group(
                    "Number",
                    column()
                        .gap_1()
                        .child(self.picker(
                            "number-format",
                            number_format_name(&self.sheet_format.number_format).to_owned(),
                            130.,
                            Menu::NumberFormat,
                            cx,
                        ))
                        .child(div().flex().child(tool_button(
                            "percent",
                            "percent",
                            self.send(Percent, |_| true),
                        ))),
                ))
                .child(group(
                    "Cells",
                    column()
                        .gap_0p5()
                        .child(self.menu_labelled(
                            "cells",
                            "table",
                            "Rows, columns",
                            Menu::Cells,
                            cx,
                        ))
                        .child(self.menu_labelled(
                            "merge",
                            "align-center",
                            "Merge",
                            Menu::Merge,
                            cx,
                        ))
                        .child(self.menu_labelled(
                            "freeze",
                            "layout-template",
                            "Freeze",
                            Menu::Freeze,
                            cx,
                        )),
                ))
                .child(group(
                    "Editing",
                    column()
                        .gap_0p5()
                        .child(labelled(
                            "sum",
                            "sigma",
                            "AutoSum",
                            self.send(AutoSum, |_| true),
                        ))
                        .child(self.menu_labelled(
                            "sort",
                            "list-ordered",
                            "Sort, filter",
                            Menu::SortFilter,
                            cx,
                        ))
                        .child(self.menu_labelled(
                            "fill-cells",
                            "copy-plus",
                            "Fill",
                            Menu::CellsFill,
                            cx,
                        )),
                )),
            Kind::Presentation => bar
                .child(self.slides_group(cx))
                .child(self.word_font_group(cx))
                .child(self.slides_paragraph_group(cx))
                .child(self.drawing_group(cx))
                .child(self.arrange_group(cx))
                .child(group(
                    "Slide Show",
                    column()
                        .gap_0p5()
                        .child(labelled(
                            "show-start",
                            "play",
                            "From Beginning",
                            Some(self.slide(
                                SlideCommand::Show {
                                    from_current: false,
                                },
                                cx,
                            )),
                        ))
                        .child(labelled(
                            "show-current",
                            "presentation",
                            "From Current Slide",
                            Some(self.slide(SlideCommand::Show { from_current: true }, cx)),
                        )),
                )),
        }
    }

    fn page(&self) -> Stateful<Div> {
        if let Some(view) = &self.document.view {
            return div()
                .id("page-area")
                .flex_1()
                .min_w_0()
                .h_full()
                .child(view.clone());
        }
        let page = div()
            .w(px(794.))
            .min_h(px(1123.))
            .flex_none()
            .bg(rgb(theme::SURFACE))
            .shadow_md()
            .p(px(96.));
        div()
            .id("page-area")
            .flex_1()
            .min_w_0()
            .overflow_scroll()
            .bg(rgb(theme::CANVAS))
            .flex()
            .flex_col()
            .items_center()
            .py_5()
            .child(
                page.text_size(px(15.))
                    .text_color(rgb(theme::MUTED))
                    .child("Your document goes here. Typing on the page is being built."),
            )
    }

    fn sheet(&self, cx: &mut Context<Self>) -> Div {
        if let Some(view) = &self.sheet.view {
            return div().flex().flex_1().min_w_0().h_full().child(view.clone());
        }
        let (row, col) = self.cell;
        let header = |active: bool| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(22.))
                .border_r_1()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(if active { 0xcfe8d9 } else { theme::RIBBON }))
                .text_size(px(12.))
        };
        let formula_bar = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .w(px(84.))
                    .text_center()
                    .border_r_1()
                    .border_color(rgb(theme::BORDER))
                    .child(format!("{}{}", column_name(col), row + 1)),
            )
            .child(
                div()
                    .px_3()
                    .italic()
                    .text_color(rgb(theme::MUTED))
                    .child("fx"),
            );
        let column_headers = div()
            .flex()
            .child(header(false).w(px(44.)))
            .children((0..COLS).map(|c| header(c == col).w(px(84.)).child(column_name(c))));
        let mut rows = Vec::new();
        for r in 0..ROWS {
            let mut line = div()
                .flex()
                .child(header(r == row).w(px(44.)).child((r + 1).to_string()));
            for c in 0..COLS {
                line = line.child(
                    div()
                        .id(("cell", (r * COLS + c) as usize))
                        .flex_none()
                        .w(px(84.))
                        .h(px(22.))
                        .map(|d| {
                            if (r, c) == (row, col) {
                                d.border_2().border_color(rgb(theme::EXCEL))
                            } else {
                                d.border_r_1()
                                    .border_b_1()
                                    .border_color(rgb(theme::GRID_LINE))
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.cell = (r, c);
                            window.focus(&this.focus, cx);
                            cx.notify();
                        })),
                );
            }
            rows.push(line);
        }
        let sheet_tabs = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .px_3()
            .gap_2()
            .bg(rgb(theme::RIBBON))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .px_3()
                    .border_b_2()
                    .border_color(rgb(theme::EXCEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::EXCEL))
                    .child("Sheet1"),
            )
            .child(icon("plus", 14., theme::MUTED));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .bg(rgb(theme::SURFACE))
            .child(formula_bar)
            .child(
                div()
                    .id("grid")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .child(column_headers)
                    .children(rows),
            )
            .child(sheet_tabs)
    }

    fn status(&self) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(24.))
            .px_3()
            .bg(rgb(theme::RIBBON))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .text_color(rgb(theme::MUTED))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(self.pane().status.clone().unwrap_or_else(|| {
                        match self.kind {
                            Kind::Word => "Page 1 of 1",
                            Kind::Excel => "Ready",
                            Kind::Presentation => "Slide 1 of 1",
                        }
                        .to_string()
                    }))
                    .children(
                        self.pane()
                            .state
                            .and_then(|s| s.words)
                            .map(|n| format!("{} {}", n, if n == 1 { "word" } else { "words" })),
                    ),
            )
            .child("100%")
    }
}

impl EventEmitter<ShellEvent> for Shell {}
/// The commands only the spreadsheet ribbon has.
impl EventEmitter<SheetCommand> for Shell {}

impl Focusable for Shell {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    /// The File tab: new, open, save and recent files.
    fn file_page(&self, cx: &mut Context<Self>) -> Div {
        let accent = self.accent();
        let item = |id: &'static str, name: &str, label: &'static str, click: Option<Click>| {
            enable(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .child(icon(name, 18., theme::SURFACE))
                    .child(label),
                click,
                gpui::white().opacity(0.2),
            )
        };
        let can_save = true;
        let menu = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(220.))
            .py_3()
            .gap_0p5()
            .bg(rgb(accent))
            .text_color(rgb(theme::SURFACE))
            .text_size(px(14.))
            .child(item(
                "file-back",
                "arrow-left",
                "Back",
                Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.tab = 1;
                    this.focus_editor(window, cx);
                    cx.notify();
                }))),
            ))
            .child(div().h_3())
            .child(item(
                "file-new-doc",
                "file-text",
                "New document",
                Some(self.file(FileCommand::New(Kind::Word), cx)),
            ))
            .child(item(
                "file-new-sheet",
                "sheet",
                "New spreadsheet",
                Some(self.file(FileCommand::New(Kind::Excel), cx)),
            ))
            .child(item(
                "file-new-slides",
                "presentation",
                "New presentation",
                Some(self.file(FileCommand::New(Kind::Presentation), cx)),
            ))
            .child(item(
                "file-open",
                "folder-open",
                "Open",
                Some(self.file(FileCommand::Open, cx)),
            ))
            .child(item(
                "file-save",
                "save",
                "Save",
                can_save.then(|| self.file(FileCommand::Save, cx)),
            ))
            .child(item(
                "file-save-as",
                "save",
                "Save as",
                can_save.then(|| self.file(FileCommand::SaveAs, cx)),
            ))
            .child(item(
                "file-save-pdf",
                "file-text",
                "Save as PDF",
                (self.kind != Kind::Excel).then(|| self.file(FileCommand::SavePdf, cx)),
            ));
        let note: Option<Div> = None;
        div().flex().flex_1().min_h_0().child(menu).child(
            div()
                .id("file-page")
                .flex_1()
                .overflow_y_scroll()
                .bg(rgb(theme::PANEL))
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .pt_8()
                .pb_8()
                .children(note)
                .child(recent_list(
                    &self.recent,
                    "Files you open or save will be listed here.",
                    |path| ShellEvent::File(FileCommand::OpenPath(PathBuf::from(path.as_ref()))),
                    |path| {
                        ShellEvent::File(FileCommand::RemoveRecent(PathBuf::from(path.as_ref())))
                    },
                    cx,
                )),
        )
    }

    fn notice_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.notice.clone()?;
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .bg(rgb(theme::WARN))
                .border_b_1()
                .border_color(rgb(theme::WARN_BORDER))
                .child(div().flex_1().child(notice))
                .child(
                    div()
                        .id("notice-close")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::WARN_BORDER)))
                        .on_click(cx.listener(|this, _, _, cx| this.set_notice(None, cx)))
                        .child(icon("x", 14., theme::TEXT)),
                ),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("shell")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .bg(rgb(theme::SURFACE))
            .on_action(
                cx.listener(|_, _: &Open, _, cx| cx.emit(ShellEvent::File(FileCommand::Open))),
            )
            .on_action(
                cx.listener(|_, _: &Save, _, cx| cx.emit(ShellEvent::File(FileCommand::Save))),
            )
            .on_action(
                cx.listener(|_, _: &SaveAs, _, cx| cx.emit(ShellEvent::File(FileCommand::SaveAs))),
            )
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::HOVER)))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    cx.emit(ShellEvent::File(FileCommand::OpenPath(path.clone())));
                }
            }));
        let busy = self.busy.clone().map(|text| {
            div()
                .id("busy")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::white().opacity(0.7))
                .occlude()
                .child(
                    div()
                        .px_5()
                        .py_3()
                        .rounded_lg()
                        .shadow_md()
                        .bg(rgb(theme::SURFACE))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .text_size(px(15.))
                        .child(text),
                )
        });
        let notice = self.notice_bar(cx);
        if let Some(home) = &self.home {
            return root
                .children(notice)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(div().flex_1().min_w_0().h_full().child(home.clone()))
                        .when(self.home_settings, |d| d.child(self.chat.clone())),
                )
                .children(busy);
        }
        let root = root.child(self.title_strip(cx)).children(notice);
        if self.tab == 0 {
            return root.child(self.file_page(cx)).children(busy);
        }
        let body = div().flex().flex_1().min_h_0();
        let body = match self.kind {
            Kind::Word => body.child(self.page()),
            Kind::Excel => body.child(self.sheet(cx)),
            Kind::Presentation => body.child(self.slides_area()),
        };
        root.child(self.tabs(cx))
            .child(self.ribbon(cx))
            .child(body.when(self.chat_open, |d| d.child(self.chat.clone())))
            .child(self.status())
            .children(busy)
    }
}

/// `A`, `Z`, `AA` and so on, from a zero-based column number.
pub fn column_name(mut col: u32) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    name.iter().rev().map(|b| *b as char).collect()
}

fn column() -> Div {
    div().flex().flex_col()
}

fn group(label: &'static str, content: impl IntoElement) -> Div {
    column()
        .flex_none()
        .justify_between()
        .items_center()
        .px_3()
        .border_r_1()
        .border_color(rgb(theme::BORDER))
        .child(content)
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(label),
        )
}

/// A button that runs `click`, or a visibly disabled one if there is none.
/// Pressing it leaves the keyboard focus where it was.
fn enable(button: Stateful<Div>, click: Option<Click>, hover: impl Into<Hsla>) -> Stateful<Div> {
    let hover = hover.into();
    match click {
        Some(click) => button
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(click),
        None => button.opacity(DISABLED),
    }
}

fn button(id: &'static str, click: Option<Click>) -> Stateful<Div> {
    enable(div().id(id).rounded_md(), click, rgb(theme::HOVER))
}

fn tool_button(id: &'static str, name: &str, click: Option<Click>) -> Stateful<Div> {
    button(id, click).p_1().child(icon(name, 16., theme::TEXT))
}

fn labelled(
    id: &'static str,
    name: &str,
    label: &'static str,
    click: Option<Click>,
) -> Stateful<Div> {
    button(id, click)
        .flex()
        .items_center()
        .gap_1p5()
        .px_1p5()
        .py_0p5()
        .child(icon(name, 14., theme::TEXT))
        .child(label)
}

fn big(id: &'static str, name: &str, label: &'static str, click: Option<Click>) -> Stateful<Div> {
    button(id, click)
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .child(icon(name, 24., theme::TEXT))
        .child(label)
}

/// The name of a format code in the ribbon; "Custom" for one not offered.
fn number_format_name(code: &str) -> &'static str {
    match code {
        "General" => "General",
        "0%" => "Percentage",
        _ => NUMBER_FORMATS
            .iter()
            .find(|(c, _)| *c == code)
            .map_or("Custom", |(_, name)| name),
    }
}

/// "11", "10.5"
fn size_label(points: f32) -> String {
    if points.fract() == 0.0 {
        format!("{points:.0}")
    } else {
        format!("{points}")
    }
}

fn style_card(
    id: &'static str,
    label: &'static str,
    size: f32,
    color: u32,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(92.))
        .h(px(50.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(if active { theme::WORD } else { theme::BORDER }))
        .bg(rgb(theme::SURFACE))
        .text_size(px(size))
        .text_color(rgb(color))
        .child(label)
}

/// The presentation's ribbon and area.
impl Shell {
    fn slide(&self, command: SlideCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Slides(command.clone()));
            cx.notify();
        }))
    }

    /// Entries of the New slide, Fill and Outline lists.
    fn slide_entries(&self, menu: Menu, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let entry = |this: &Self,
                     id: usize,
                     label: String,
                     command: SlideCommand,
                     swatch: Option<Option<u32>>,
                     cx: &mut Context<Self>| {
            enable(
                div()
                    .id(("slide-menu-entry", id))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .children(swatch.map(|c| {
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(rgb(c.unwrap_or(theme::SURFACE)))
                    }))
                    .child(label),
                Some(this.slide(command, cx)),
                rgb(theme::HOVER),
            )
        };
        match menu {
            Menu::Layout => self
                .layouts
                .clone()
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    entry(
                        self,
                        i,
                        name.to_string(),
                        SlideCommand::NewSlide(i),
                        None,
                        cx,
                    )
                })
                .collect(),
            Menu::Fill | Menu::Outline => SHAPE_COLORS
                .iter()
                .enumerate()
                .map(|(i, (c, name))| {
                    let command = if menu == Menu::Fill {
                        SlideCommand::Fill(*c)
                    } else {
                        SlideCommand::Outline(*c)
                    };
                    entry(self, i, name.to_string(), command, Some(*c), cx)
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn slides_group(&self, cx: &mut Context<Self>) -> Div {
        group(
            "Slides",
            div()
                .flex()
                .gap_1()
                .child(
                    column()
                        .child(big(
                            "new-slide",
                            "layout-template",
                            "New Slide",
                            Some(self.toggle_menu(Menu::Layout, cx)),
                        ))
                        .children(self.menu_list(Menu::Layout, cx)),
                )
                .child(
                    column()
                        .gap_0p5()
                        .child(labelled(
                            "duplicate-slide",
                            "copy-plus",
                            "Duplicate",
                            Some(self.slide(SlideCommand::Duplicate, cx)),
                        ))
                        .child(labelled(
                            "delete-slide",
                            "trash-2",
                            "Delete",
                            Some(self.slide(SlideCommand::Delete, cx)),
                        )),
                )
                .child(column().gap_0p5().child(labelled(
                    "hide-slide",
                    "eye-off",
                    "Hide",
                    Some(self.slide(SlideCommand::Hide, cx)),
                ))),
        )
    }

    fn slides_paragraph_group(&self, cx: &mut Context<Self>) -> Div {
        use FormatCommand as F;
        let f = self.format.clone();
        let align = |this: &Self, id, name, a: ParaAlign, cx: &mut Context<Self>| {
            this.format_button(id, name, f.align == a, F::Align(a), cx)
        };
        group(
            "Paragraph",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(self.format_button("bullets", "list", f.bullets, F::Bullets, cx))
                        .child(self.format_button(
                            "numbers",
                            "list-ordered",
                            f.numbers,
                            F::Numbers,
                            cx,
                        ))
                        .child(tool_button(
                            "outdent",
                            "indent-less",
                            Some(self.format(F::Indent(false), cx)),
                        ))
                        .child(tool_button(
                            "indent",
                            "indent-more",
                            Some(self.format(F::Indent(true), cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(align(self, "left", "align-left", ParaAlign::Left, cx))
                        .child(align(self, "center", "align-center", ParaAlign::Center, cx))
                        .child(align(self, "right", "align-right", ParaAlign::Right, cx))
                        .child(align(
                            self,
                            "justify",
                            "align-justify",
                            ParaAlign::Justify,
                            cx,
                        )),
                ),
        )
    }

    fn drawing_group(&self, cx: &mut Context<Self>) -> Div {
        let insert = |this: &Self, id, name, shape: NewShape, cx: &mut Context<Self>| {
            tool_button(id, name, Some(this.slide(SlideCommand::Insert(shape), cx)))
        };
        group(
            "Drawing",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(insert(self, "insert-text", "type", NewShape::TextBox, cx))
                        .child(insert(
                            self,
                            "insert-rect",
                            "rectangle-horizontal",
                            NewShape::Rect,
                            cx,
                        ))
                        .child(insert(
                            self,
                            "insert-round",
                            "rectangle-rounded",
                            NewShape::RoundRect,
                            cx,
                        ))
                        .child(insert(
                            self,
                            "insert-ellipse",
                            "circle",
                            NewShape::Ellipse,
                            cx,
                        ))
                        .child(insert(self, "insert-line", "minus", NewShape::Line, cx))
                        .child(tool_button(
                            "insert-picture",
                            "image",
                            Some(self.slide(SlideCommand::Picture, cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(self.menu_button("fill", "paint-bucket", Menu::Fill, cx))
                        .child(self.menu_button("outline", "pen-line", Menu::Outline, cx))
                        .child(tool_button(
                            "to-front",
                            "bring-to-front",
                            Some(self.slide(SlideCommand::BringToFront, cx)),
                        ))
                        .child(tool_button(
                            "to-back",
                            "send-to-back",
                            Some(self.slide(SlideCommand::SendToBack, cx)),
                        )),
                ),
        )
    }

    fn slides_area(&self) -> Stateful<Div> {
        let area = div().id("slides-area").flex_1().min_w_0().h_full();
        match &self.slides.view {
            Some(view) => area.child(view.clone()),
            None => area.bg(rgb(theme::CANVAS)),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::column_name;

    #[test]
    fn column_names_match_excel() {
        let known = [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA")];
        for (col, name) in known {
            assert_eq!(column_name(col), name);
        }
        assert_eq!(column_name(16_383), "XFD");
    }
}
