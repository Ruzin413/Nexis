//! The main window: title strip, ribbon, document area, status bar, chat.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{
    Action, AnyElement, AnyEntity, AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter,
    ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla, MouseButton, SharedString, Stateful,
    Window, anchored, deferred, div, prelude::*, px,
};

use crate::actions::{
    CompareWith, Copy, Cut, EditState, FoldRibbon, FormatCommand, FormatState, Open, OtherPane,
    Paste, PasteOurs, PasteText, PasteTheirs, Redo, Save, SaveAs, SheetCommand, SheetFormat,
    SlideCommand, Undo, WordCommand,
};
use crate::chat::{Chat, ChatEvent};
use crate::dialog::{self, Layer};
use crate::frame;
use crate::home::{Home, HomeEvent, RecentRow, RecoveryRow, Start};
use crate::icons::icon;
use crate::names::Named;
use crate::pane::{self, Side};
use crate::settings::{OpenSettings, Section, Settings, SettingsEvent};
use crate::theme::{self, rgb};
use crate::updates::UpdateCard;
use ribbon::{Act, Button, Choices, Entry, Group, Tab};

mod equation;
pub mod file_page;
mod home_slides;
pub mod number;
mod pdf;
pub mod pickers;
pub mod ribbon;
mod sheet;
mod sheet_data;
mod sheet_data_look;
mod sheet_data_pivots;
mod sheet_data_tables;
mod sheet_formulas;
mod sheet_home;
mod sheet_insert;
mod sheet_layout;
mod sheet_layout_header;
mod sheet_layout_themes;
mod sheet_more;
mod sheet_objects;
mod sheet_proof;
mod sheet_review;
mod sheet_view;
mod slides;
mod slides_animations;
mod slides_chart;
mod slides_clip;
mod slides_design;
mod slides_gallery;
mod slides_insert;
mod slides_object;
mod slides_review;
mod slides_sections;
mod slides_shape;
mod slides_shape_tabs;
mod slides_show;
mod slides_table;
mod slides_transitions;
mod slides_view;
mod slides_view_master;
mod templates;
mod word;
mod word_design;
mod word_design_text;
mod word_design_themes;
mod word_header;
mod word_home;
mod word_insert;
mod word_layout;
mod word_objects;
mod word_objects_cover;
mod word_objects_special;
mod word_outline;
mod word_refs;
mod word_refs_mail;
mod word_review;
mod word_table;
mod word_table_groups;
mod word_view;

pub use pdf::{Making, PDF, Password, PdfCommand, PdfFit, PdfSide, PdfState};
pub use sheet::{CELL_FILLS, NUMBER_FORMATS};
pub use sheet_data_pivots::{PivotCommand, PivotPiece, PivotShape, SheetPivot};
pub use sheet_data_tables::{
    SheetTable, StyleTile, StyleTiles, TILE_COLS, TILE_ROWS, TableCommand, TablePart, TileCell,
};
pub use templates::TemplateCommand;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Word,
    Excel,
    Presentation,
    /// A PDF file, to read.
    Pdf,
}

impl Kind {
    /// The kinds that are edited and saved.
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
    /// Shows the selected text or cells in a font, instead of the one shown
    /// before; `None` takes it back.
    TryFont(Option<String>),
    /// A command of the presentation ribbon.
    Slides(SlideCommand),
    /// A command only the Word ribbon has.
    Word(WordCommand),
    /// Shows on the page what a command would do, instead of the one shown
    /// before; `None` takes it back.
    TryWord(Option<WordCommand>),
    /// A command of the bar above a PDF file.
    Pdf(PdfCommand),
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
    (Some(0x7F7F7F), "Gray"),
    (Some(0x000000), "Black"),
];

/// A drop-down list open under a ribbon field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Slides(slides::SlideMenu),
    PdfZoom,
    Word(word::WordMenu),
}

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
    (Some(0x7F7F7F), "Gray"),
];
/// Highlight colours, as Word's highlight palette has them.
pub const HIGHLIGHTS: [(Option<u32>, &str); 6] = [
    (None, "No color"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0x00FF00), "Bright green"),
    (Some(0x00FFFF), "Turquoise"),
    (Some(0xFF00FF), "Pink"),
    (Some(0xC0C0C0), "Gray"),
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
    /// Open this protected PDF file.
    Unlock(PathBuf, Password),
    RemoveRecent(PathBuf),
    Save,
    SaveAs,
    /// Write the document or the slides to a PDF file.
    SavePdf,
    /// Make a Word document of the PDF file that shows.
    PdfToWord,
    /// Do so no longer.
    StopPdfToWord,
    /// Ask for another Word file and show what is different.
    Compare(CompareWith),
    /// Close what is open and show the start page.
    Home,
    /// The same, but of several windows only this one closes.
    Close,
    /// Restore the recovered work with this id.
    Restore(usize),
    DiscardRecovery(usize),
    /// The Info page opened: answer with [`Shell::set_file_info`].
    ShowInfo,
    /// The page for printing opened.
    ShowPrint,
    SetProperties(Box<file_page::FileProperties>),
    /// Take the instructions for the AI out of the file.
    RemoveInstructions,
    /// An earlier version of the file, as a copy without a name or in the
    /// place of what is open.
    OpenVersion {
        id: i64,
        copy: bool,
    },
    /// Ask for a file, and make a new one with the same content.
    NewFrom,
    Template(TemplateCommand),
    ShowInFolder(PathBuf),
    /// Another window on the workbook that is open.
    NewWindow,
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
    settings: Entity<Settings>,
    /// The settings page covers the rest; true with what had the keyboard
    /// before.
    settings_open: Option<Option<FocusHandle>>,
    kind: Kind,
    tab: usize,
    /// One of several windows on a file: no other kinds to go to.
    only_kind: bool,
    has_chat: bool,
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
    update: Option<Entity<UpdateCard>>,
    /// What there is to say about the file of one kind, shown with it only.
    file_notices: HashMap<Kind, SharedString>,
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
    /// The PDF view and its bar.
    pdf: pdf::PdfPart,
    slide_ribbon: slides::Ribbon,
    word_ribbon: word::Ribbon,
    ribbon: ribbon::Ribbon,
    file_part: file_page::FilePart,
    templates: templates::Part,
    side: Entity<Side>,
    dialogs: Entity<Layer>,
    /// Keys for the ribbon, which come before all others.
    _keys: gpui::Subscription,
}

impl Shell {
    /// Opens on the start page unless `kind` says what to edit.
    pub fn new(kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chat = cx.new(Chat::new);
        cx.subscribe_in(&chat, window, |this, _, event, window, cx| match event {
            ChatEvent::Close => {
                this.chat_open = false;
                cx.notify();
            }
            ChatEvent::OpenSettings => this.open_settings(Section::Ai, window, cx),
            _ => {}
        })
        .detach();
        let settings = cx.new(Settings::new);
        cx.subscribe_in(&settings, window, |this, _, event, window, cx| {
            if let SettingsEvent::Close = event {
                this.close_settings(window, cx);
            }
        })
        .detach();
        let side = pane::side(window, cx);
        cx.observe(&side, |_, _, cx| cx.notify()).detach();
        window.focus(&chat.focus_handle(cx), cx);
        let mut shell = Self {
            home: None,
            settings,
            settings_open: None,
            kind: Kind::Word,
            tab: 1,
            only_kind: false,
            has_chat: true,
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
            update: None,
            file_notices: HashMap::new(),
            format: FormatState::default(),
            sheet_format: SheetFormat::default(),
            menu: None,
            document_title: "Document1".into(),
            document_modified: false,
            slides: Pane::default(),
            slides_title: "Presentation1".into(),
            slides_modified: false,
            pdf: pdf::PdfPart::new(cx),
            slide_ribbon: Default::default(),
            word_ribbon: Default::default(),
            ribbon: Default::default(),
            file_part: Default::default(),
            templates: Default::default(),
            side,
            dialogs: dialog::layer(window, cx),
            _keys: ribbon::keys(window, cx),
        };
        shell.ribbon.folded = crate::habits::habits(cx).ribbon_folded;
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
            home.set_strip(self.templates.strip.clone(), cx);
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
                HomeEvent::Settings => {
                    return this.open_settings(Section::General, window, cx);
                }
            };
            cx.emit(ShellEvent::File(command));
        })
        .detach();
        window.focus(&home.focus_handle(cx), cx);
        self.home = Some(home);
        self.settings_open = None;
        self.leave_templates();
        self.tab = 1;
        cx.notify();
    }

    /// The settings page, for the app to fill and to answer.
    pub fn settings(&self) -> Entity<Settings> {
        self.settings.clone()
    }

    pub fn open_settings(&mut self, part: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open.get_or_insert_with(|| window.focused(cx));
        self.menu = None;
        self.settings.update(cx, |s, cx| s.show(part, window, cx));
        cx.notify();
    }

    /// Back to what the settings covered.
    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.settings_open.take() {
            if let Some(focus) = before {
                window.focus(&focus, cx);
            }
            cx.notify();
        }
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
            self.chat_open = self.has_chat;
        }
        self.settings_open = None;
        self.leave_templates();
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
            Kind::Pdf => self.pdf.title.to_string(),
        }
    }

    /// The presentation: the view fills the area under the ribbon.
    pub fn set_slides(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.side
            .update(cx, |side, cx| side.clear(Kind::Presentation, cx));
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

    /// Says something about the file of this kind, until another one is
    /// opened: it is not shown over the others.
    pub fn set_file_notice(
        &mut self,
        kind: Kind,
        notice: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        match notice {
            Some(notice) => self.file_notices.insert(kind, notice),
            None => self.file_notices.remove(&kind),
        };
        cx.notify();
    }

    /// The card that asks about new versions, over everything else.
    pub fn set_update_card(&mut self, card: Entity<UpdateCard>, cx: &mut Context<Self>) {
        cx.observe(&card, |_, _, cx| cx.notify()).detach();
        self.update = Some(card);
        cx.notify();
    }

    /// It lies below the buttons at the top right.
    fn update_card(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let on_start_page = self.home.is_some() && self.settings_open.is_none();
        let card = self.update.clone()?;
        let shows = card.read(cx).shows(on_start_page) && self.dialogs.read(cx).is_empty();
        let (top, right) = card.read(cx).place();
        shows.then(|| deferred(div().absolute().top(top).right(right).child(card)))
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

    /// One of several windows on a file shows no other kinds.
    pub fn set_only_kind(&mut self, only: bool, cx: &mut Context<Self>) {
        self.only_kind = only;
        cx.notify();
    }

    /// For a window nobody answers the chat of.
    pub fn without_chat(&mut self, cx: &mut Context<Self>) {
        (self.has_chat, self.chat_open) = (false, false);
        cx.notify();
    }

    /// Keeps an app object alive until the window closes.
    pub fn keep(&mut self, entity: AnyEntity) {
        self.kept.push(entity);
    }

    /// The Word page: the view fills the area under the ribbon and draws
    /// its own page and scrolling.
    pub fn set_document(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.side.update(cx, |side, cx| side.clear(Kind::Word, cx));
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
        self.side.update(cx, |side, cx| side.clear(Kind::Excel, cx));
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
            let typed = self.sheet_format.page.header.is_some();
            self.sheet_format = format;
            self.follow_sheet_header(typed);
            // The tab went with what it was for.
            if self.kind == Kind::Excel && !self.sheet_tabs().iter().any(|t| t.0 == self.tab) {
                self.tab = 1;
                self.menu = None;
            }
            cx.notify();
        }
    }

    /// The formatting the ribbon now shows.
    fn text_format(&self) -> &FormatState {
        match self.kind {
            Kind::Excel => &self.sheet_format.text,
            Kind::Word | Kind::Presentation | Kind::Pdf => &self.format,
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

    /// From the page to the pane beside it, and back.
    fn other_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.pane().focus.clone();
        let in_page = page.is_some_and(|f| f.contains_focused(window, cx));
        let side = match (self.side.read(cx).focus_of_seen(), self.chat_open) {
            (Some(focus), _) => Some(focus),
            (None, true) => Some(self.chat.focus_handle(cx)),
            _ => None,
        };
        match side.filter(|_| in_page) {
            Some(focus) => window.focus(&focus, cx),
            None => {
                self.focus_editor(window, cx);
            }
        }
    }

    fn pane(&self) -> &Pane {
        match self.kind {
            Kind::Word => &self.document,
            Kind::Excel => &self.sheet,
            Kind::Presentation => &self.slides,
            Kind::Pdf => &self.pdf.pane,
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
        self.side.update(cx, |side, cx| side.set_kind(kind, cx));
        self.update_chat_document(cx);
        if !self.tab_names().iter().any(|t| t.0 == self.tab) {
            self.tab = 1;
        }
        cx.emit(ShellEvent::KindChanged(kind));
        cx.notify();
    }

    /// Tells the chat which document it is about.
    fn update_chat_document(&mut self, cx: &mut Context<Self>) {
        let (name, suggestions) = match self.kind {
            Kind::Word => (
                self.document_title.clone(),
                [
                    "Summarize this document",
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
                    "Summarize these slides",
                    "Which slide is the most crowded?",
                    "Suggest a better title for each slide",
                ],
            ),
            Kind::Pdf => (
                self.pdf.title.clone(),
                [
                    "Summarize this file",
                    "What are the main points, with page numbers?",
                    "What does the page I am reading say?",
                ],
            ),
        };
        self.chat.update(cx, |chat, cx| {
            chat.set_document(name, suggestions, self.kind != Kind::Pdf, cx)
        });
    }

    fn accent(&self) -> u32 {
        match self.kind {
            Kind::Word => theme::WORD,
            Kind::Excel => theme::EXCEL,
            Kind::Presentation => theme::POWERPOINT,
            Kind::Pdf => PDF,
        }
    }

    fn title_strip(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        use ribbon::tip;
        let white = gpui::white().opacity(0.2);
        let on_accent = |id: &'static str, name: &str| {
            div()
                .id(id)
                .named_by(&id.into())
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(white))
                .child(icon(name, 16., theme::ON_ACCENT))
        };
        let command = |id: &'static str, name: &str, click: Option<Click>| {
            enable(
                div()
                    .id(id)
                    .named_by(&id.into())
                    .p_1()
                    .rounded_md()
                    .child(icon(name, 16., theme::ON_ACCENT)),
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
                .named_as(gpui::Role::Tab, label)
                .when(self.kind == kind, |d| d.bg(gpui::white().opacity(0.25)))
                .hover(|s| s.bg(gpui::white().opacity(0.2)))
                .child(icon(name, 14., theme::ON_ACCENT))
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
        let pdf = (!self.pdf.title.is_empty()).then(|| {
            mode("pdf", "PDF", "file-text", Kind::Pdf).on_click(cx.listener(
                |this, _, window, cx| {
                    this.set_kind(Kind::Pdf, cx);
                    this.tab = this.tab.min(1);
                    this.focus_editor(window, cx);
                },
            ))
        });
        let toggle =
            on_accent("toggle-chat", "panel-right").on_click(cx.listener(|this, _, window, cx| {
                // Behind another pane it comes to the front first.
                let behind = this.chat_open && !this.side.read(cx).sees_chat();
                this.chat_open = behind || !this.chat_open;
                if this.chat_open {
                    this.side.update(cx, |side, cx| side.see_chat(cx));
                    window.focus(&this.chat.focus_handle(cx), cx);
                }
                cx.notify();
            }));
        let left = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                on_accent("home", "house")
                    .tooltip(tip("Start page", "Ctrl+W", "Closes what is open."))
                    .on_click(self.file(FileCommand::Home, cx)),
            )
            .child(
                command("save", "save", Some(self.file(FileCommand::Save, cx)))
                    .tooltip(tip("Save", "Ctrl+S", "")),
            )
            .child(
                command("undo", "undo-2", self.send(Undo, |s| s.can_undo))
                    .tooltip(tip("Undo", "Ctrl+Z", "")),
            )
            .child(
                command("redo", "redo-2", self.send(Redo, |s| s.can_redo))
                    .tooltip(tip("Redo", "Ctrl+Y", "")),
            );
        let right = div()
            .flex()
            .items_center()
            .gap_1()
            .when(!self.only_kind, |d| {
                d.child(word).child(excel).child(powerpoint).children(pdf)
            })
            .child(div().w_2())
            .when(self.has_chat, |d| d.child(toggle))
            .children(frame::buttons(theme::ON_ACCENT, window));
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(40.))
            .px_3()
            .bg(rgb(self.accent()))
            .text_color(rgb(theme::ON_ACCENT))
            .child(frame::part(left, window))
            .child(self.title())
            .child(frame::part(right, window));
        frame::moves(bar, window)
    }

    /// The ribbon's tabs in the order shown, each with its number.
    fn tab_names(&self) -> Vec<(usize, &'static str)> {
        if self.kind == Kind::Presentation {
            return slides::tabs(
                self.slide_ribbon.state.view.master.is_some(),
                &self.slide_ribbon.state.object,
            );
        }
        if self.kind == Kind::Pdf {
            return vec![(0, TABS[0]), (1, TABS[1])];
        }
        if self.kind == Kind::Excel {
            return self.sheet_tabs();
        }
        self.word_tabs()
    }

    fn ribbon_tabs(&self) -> Vec<Tab> {
        let excel = self.kind == Kind::Excel;
        self.tab_names()
            .into_iter()
            .map(|(id, name)| Tab {
                id,
                name,
                letters: ribbon::tab_letters(name, excel),
            })
            .collect()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let accent = self.accent();
        div()
            .flex()
            .flex_none()
            .px_2()
            .bg(rgb(theme::RIBBON))
            // The page keeps the keyboard.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .children(self.ribbon_tabs().into_iter().map(|tab| {
                let active = tab.id == self.tab && (!self.ribbon.folded || self.ribbon.peek);
                let id = tab.id;
                div()
                    .id(("tab", id))
                    .relative()
                    .flex_none()
                    .px_3()
                    .pt_1p5()
                    .pb_1()
                    .border_b_2()
                    .border_color(rgb(if active { accent } else { theme::RIBBON }))
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .named_as(gpui::Role::Tab, tab.name)
                    .child(tab.name)
                    .children(self.tab_mark(tab.letters))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        // The first click of a double one has shown the tab.
                        if e.click_count() == 2 && id != 0 {
                            let folded = this.ribbon_is_folded();
                            this.fold_ribbon(!folded, window, cx);
                        } else {
                            this.show_tab(id, window, cx);
                        }
                    }))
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
        let entries: Vec<Stateful<Div>> = match menu {
            Menu::Slides(m) => self.slide_menu_entries(m, cx),
            Menu::PdfZoom => self.pdf_zooms(cx),
            Menu::Word(m) => self.word_entries(m, cx),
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

    /// The groups of the tab shown, if its owner gives them as such.
    fn tab_groups(&self, cx: &mut Context<Self>) -> Option<Vec<Group>> {
        let groups = match self.kind {
            Kind::Word => self.word_groups(self.tab, cx),
            Kind::Excel => Some(self.sheet_groups()),
            Kind::Presentation => self.slide_groups(self.tab, cx),
            // It has a bar of its own.
            Kind::Pdf => None,
        };
        if groups.is_some() || self.tab != 1 {
            return groups;
        }
        let mut home = vec![self.clipboard_group()];
        match self.kind {
            Kind::Presentation => {
                home.push(self.slide_page_group());
                home.extend(self.slide_home_groups());
                home.push(self.show_group());
            }
            Kind::Word | Kind::Excel | Kind::Pdf => return None,
        }
        Some(home)
    }

    /// Cut, copy and paste: the first group of every Home tab.
    fn clipboard_group(&self) -> Group {
        let selection = self.pane().state.is_none_or(|s| s.has_selection);
        Group::new("clipboard", "Clipboard", "clipboard-paste")
            .item(
                Button::new("paste", "clipboard-paste", "Paste")
                    .big()
                    .letters("V")
                    .keys("Ctrl+V")
                    .help("Put in what you copied or cut last.")
                    .does(Act::send(Paste))
                    .drop(|_, _| Choices::new(ways_to_paste(Kind::Presentation))),
            )
            .item(
                Button::new("cut", "scissors", "Cut")
                    .letters("X")
                    .keys("Ctrl+X")
                    .help("Take the selection out, to paste it somewhere else.")
                    .enabled(selection)
                    .does(Act::send(Cut)),
            )
            .item(
                Button::new("copy", "copy", "Copy")
                    .letters("C")
                    .keys("Ctrl+C")
                    .help("Copy the selection, to paste it somewhere else.")
                    .enabled(selection)
                    .does(Act::send(Copy)),
            )
    }

    fn show_group(&self) -> Group {
        Group::new("show", "Slide Show", "play")
            .item(
                Button::new("show-start", "play", "From Beginning")
                    .keys("F5")
                    .help("Show the slides on the whole screen, from the first one.")
                    .does(SlideCommand::Show {
                        from_current: false,
                    }),
            )
            .item(
                Button::new("show-current", "presentation", "From Current Slide")
                    .keys("Shift+F5")
                    .help("Show the slides on the whole screen, from this one.")
                    .does(SlideCommand::Show { from_current: true }),
            )
    }

    fn draw_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.kind == Kind::Pdf {
            return self.pdf_ribbon(ribbon_bar(), window, cx).into_any_element();
        }
        if let Some(groups) = self.tab_groups(cx) {
            return self.draw_ribbon(groups, window, cx).into_any_element();
        }
        self.ribbon.spots.clear();
        // Made before there was `ribbon`: what does not fit can be scrolled.
        let bar = ribbon_bar().flex_none().min_w_full();
        div()
            .id("ribbon-scroll")
            .flex()
            .flex_none()
            .overflow_x_scroll()
            .bg(rgb(theme::RIBBON))
            .child(bar)
            .into_any_element()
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
                            Kind::Pdf => "",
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
            .child(match self.kind {
                Kind::Pdf => pdf::percent(self.pdf.state.zoom),
                Kind::Word => format!("{}%", self.word_ribbon.zoom()),
                Kind::Excel => format!("{}%", self.sheet_format.view.zoom),
                Kind::Presentation => format!("{}%", self.slide_ribbon.state.view.zoom.max(1)),
            })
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
    fn notice_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        // On the start page and in the settings no file is seen.
        let file = self.home.is_none() && self.settings_open.is_none();
        let about = file.then(|| self.file_notices.get(&self.kind)).flatten();
        let notice = self.notice.as_ref().or(about)?.clone();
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
                // A long one takes a second line; its button stays in the window.
                .child(div().flex_1().min_w_0().child(notice))
                .child(
                    div()
                        .id("notice-close")
                        .flex_none()
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::WARN_BORDER)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.notice.take().is_none() {
                                this.file_notices.remove(&this.kind);
                            }
                            cx.notify();
                        }))
                        .child(icon("x", 14., theme::TEXT)),
                ),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("shell")
            .children(crate::names::frame())
            .children(self.update_card(cx))
            .track_focus(&self.focus)
            .on_modifiers_changed(
                cx.listener(|this, e, window, cx| this.ribbon_modifiers(e, window, cx)),
            )
            .on_any_mouse_down(cx.listener(|this, _, _, cx| this.ribbon_pressed(cx)))
            .on_action(cx.listener(|this, _: &FoldRibbon, window, cx| {
                let folded = this.ribbon_is_folded();
                this.fold_ribbon(!folded, window, cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .bg(rgb(theme::SURFACE))
            .on_action(cx.listener(|this, _: &crate::actions::New, _, cx| {
                // Nothing is written in a PDF file: a new document it is.
                let kind = match this.kind {
                    Kind::Pdf => Kind::Word,
                    kind => kind,
                };
                cx.emit(ShellEvent::File(FileCommand::New(kind)));
            }))
            .on_action(cx.listener(|this, _: &crate::actions::CloseFile, _, cx| {
                if !this.is_home() {
                    cx.emit(ShellEvent::File(FileCommand::Close));
                }
            }))
            .on_action(
                cx.listener(|_, _: &Open, _, cx| cx.emit(ShellEvent::File(FileCommand::Open))),
            )
            .on_action(
                cx.listener(|_, _: &Save, _, cx| cx.emit(ShellEvent::File(FileCommand::Save))),
            )
            .on_action(
                cx.listener(|_, _: &SaveAs, _, cx| cx.emit(ShellEvent::File(FileCommand::SaveAs))),
            )
            .on_action(cx.listener(|this, _: &crate::actions::Print, window, cx| {
                if !this.is_home() && !this.shows_print() {
                    this.show_print(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OtherPane, window, cx| this.other_pane(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(Section::General, window, cx)
            }))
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
                .bg(rgb(theme::SURFACE).alpha(0.7))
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
        let busy = busy.or_else(|| self.pdf_password(cx));
        let open = !self.dialogs.read(cx).is_empty();
        let dialogs = open.then(|| self.dialogs.clone());
        let notice = [self.making_bar(cx), self.notice_bar(cx)];
        let notice: Vec<Div> = notice.into_iter().flatten().collect();
        let edges = frame::edges(window);
        if self.settings_open.is_some() {
            return root
                .children(frame::strip("Nexis", window))
                .children(notice)
                .child(div().flex_1().min_h_0().child(self.settings.clone()))
                .children(dialogs)
                .children(busy)
                .children(edges);
        }
        if let Some(page) = self.templates_page() {
            return root
                .children(notice)
                .child(page)
                .children(dialogs)
                .children(busy);
        }
        if let Some(home) = &self.home {
            return root
                .children(frame::strip("Nexis", window))
                .children(notice)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(div().flex_1().min_w_0().h_full().child(home.clone())),
                )
                .children(dialogs)
                .children(busy)
                .children(edges);
        }
        let root = root.child(self.title_strip(window, cx)).children(notice);
        if self.tab == 0 {
            return root
                .child(self.file_page(cx))
                .children(dialogs)
                .children(busy)
                .children(edges);
        }
        let body = div().flex().flex_1().min_h_0();
        let body = match self.kind {
            Kind::Word => body.child(self.page()),
            Kind::Excel => body.child(self.sheet(cx)),
            Kind::Presentation => body.child(self.slides_area()),
            Kind::Pdf => body.child(self.pdf_area()),
        };
        let ribbon = match (self.ribbon.folded, self.ribbon.peek) {
            (false, _) => Some(self.draw_tab(window, cx)),
            (true, false) => None,
            // Over the document, which stays where it is.
            (true, true) => Some(self.draw_peek(window, cx)),
        };
        let chat = self.chat_open.then(|| self.chat.clone().into_any_element());
        let side = self.side.update(cx, |side, cx| side.draw(chat, window, cx));
        root.child(self.tabs(cx))
            .children(ribbon)
            .child(body.children(side))
            .child(self.status())
            .children(dialogs)
            .children(busy)
            .children(edges)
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

fn ribbon_bar() -> Div {
    div()
        .flex()
        .flex_none()
        .h(px(92.))
        .px_2()
        .py_1()
        .bg(rgb(theme::RIBBON))
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
/// What the arrow under Paste offers, in Word and PowerPoint.
fn ways_to_paste(kind: Kind) -> [Entry; 3] {
    let theirs = Entry::new("Keep the look it had");
    let ours = Entry::new("Take the look of this place")
        .help("Bold, italic, lists and tables stay; fonts, sizes and colors are the ones here.");
    // As in Office: slides have a look of their own, and pages take any.
    let (first, second) = match kind {
        Kind::Presentation => (ours, theirs.does(Act::send(PasteTheirs))),
        _ => (theirs, ours.does(Act::send(PasteOurs))),
    };
    [
        first.keys("Ctrl+V").does(Act::send(Paste)),
        second,
        Entry::new("Only the text")
            .keys("Ctrl+Shift+V")
            .does(Act::send(PasteText)),
    ]
}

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
    button(id, click)
        .named_by(&id.into())
        .p_1()
        .child(icon(name, 16., theme::TEXT))
}

fn labelled(
    id: &'static str,
    name: &str,
    label: &'static str,
    click: Option<Click>,
) -> Stateful<Div> {
    button(id, click)
        .named(label)
        .flex()
        .items_center()
        .gap_1p5()
        .px_1p5()
        .py_0p5()
        .child(icon(name, 14., theme::TEXT))
        .child(label)
}

/// "11", "10.5"
fn size_label(points: f32) -> String {
    if points.fract() == 0.0 {
        format!("{points:.0}")
    } else {
        format!("{points}")
    }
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
