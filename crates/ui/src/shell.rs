//! The main window: title strip, ribbon, document area, status bar, chat.

use std::path::PathBuf;

use gpui::{
    Action, AnyEntity, AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, FontWeight, Hsla, MouseButton, SharedString, Stateful, Window,
    anchored, deferred, div, prelude::*, px, rgb,
};

use crate::actions::{
    AutoSum, Bold, Copy, Cut, EditState, FormatCommand, FormatState, Italic, Open, ParaAlign,
    Paste, Percent, Redo, Save, SaveAs, StyleName, Undo,
};
use crate::chat::{Chat, ChatEvent};
use crate::home::{Home, HomeEvent, RecentRow, RecoveryRow, Start, recent_list};
use crate::icons::icon;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Excel,
}

/// What the shell tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    /// The Word page or the spreadsheet is now shown.
    KindChanged(Kind),
    /// A file command for the app to carry out. The shell changes nothing
    /// itself: the app may first ask about unsaved work.
    File(FileCommand),
    /// Formatting for the Word page, from the ribbon.
    Format(FormatCommand),
}

/// A drop-down list open under a ribbon field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Font,
    Size,
    Color,
    Highlight,
    Spacing,
}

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
    /// The ribbon's open drop-down list.
    menu: Option<Menu>,
    /// The Word document's name and whether it has unsaved changes.
    document_title: SharedString,
    document_modified: bool,
}

impl Shell {
    /// Opens on the start page unless `kind` says what to edit.
    pub fn new(kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chat = cx.new(Chat::new);
        cx.subscribe(&chat, |this, _, event, cx| {
            if let ChatEvent::Close = event {
                this.chat_open = false;
                cx.notify();
            }
        })
        .detach();
        window.focus(&chat.focus_handle(cx), cx);
        let mut shell = Self {
            home: None,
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
            menu: None,
            document_title: "Document1".into(),
            document_modified: false,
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
            };
            cx.emit(ShellEvent::File(command));
        })
        .detach();
        window.focus(&home.focus_handle(cx), cx);
        self.home = Some(home);
        self.tab = 1;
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
        }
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

    /// Tells the chat which document it is about. The Word chat has no
    /// editing tools yet, so it offers no edits.
    fn update_chat_document(&mut self, cx: &mut Context<Self>) {
        let (name, suggestions, can_edit) = match self.kind {
            Kind::Word => (
                self.document_title.clone(),
                [
                    "Summarise this document",
                    "What are the main points?",
                    "Which sentences are unclear?",
                ],
                false,
            ),
            Kind::Excel => (
                self.sheet_title.clone(),
                [
                    "Explain this formula",
                    "Add a totals row",
                    "Find numbers that disagree",
                ],
                true,
            ),
        };
        self.chat.update(cx, |chat, cx| {
            chat.set_document(name, suggestions, can_edit, cx)
        });
    }

    fn accent(&self) -> u32 {
        match self.kind {
            Kind::Word => theme::WORD,
            Kind::Excel => theme::EXCEL,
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
        let f = &self.format;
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

    fn word_font_group(&self, cx: &mut Context<Self>) -> Div {
        use FormatCommand as F;
        let f = self.format.clone();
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
                        .child(self.menu_button("highlight", "highlighter", Menu::Highlight, cx))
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
                .child(font_group(
                    self.send(Bold, |_| true),
                    self.send(Italic, |_| true),
                ))
                .child(group("Alignment", alignment()))
                .child(group(
                    "Number",
                    column()
                        .gap_1()
                        .child(field("General", 110.))
                        .child(div().flex().child(tool_button(
                            "percent",
                            "percent",
                            self.send(Percent, |_| true),
                        ))),
                ))
                .child(group("Cells", big("format", "table", "Format", None)))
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
                        .child(labelled("find", "search", "Find", None)),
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
                .child(div().flex_1().min_h_0().child(home.clone()))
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

fn font_group(bold: Option<Click>, italic: Option<Click>) -> Div {
    group(
        "Font",
        column()
            .gap_1()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(field("Carlito", 118.))
                    .child(field("11", 48.)),
            )
            .child(
                div()
                    .flex()
                    .gap_0p5()
                    .child(tool_button("bold", "bold", bold))
                    .child(tool_button("italic", "italic", italic))
                    .child(tool("underline", "underline"))
                    .child(tool("strike", "strikethrough"))
                    .child(tool("highlight", "highlighter"))
                    .child(tool("color", "type")),
            ),
    )
}

fn alignment() -> Div {
    div()
        .flex()
        .gap_0p5()
        .child(tool("left", "align-left"))
        .child(tool("center", "align-center"))
        .child(tool("right", "align-right"))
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

/// A formatting tool that does nothing yet.
fn tool(id: &'static str, name: &str) -> Stateful<Div> {
    tool_button(id, name, None)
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

fn field(value: &'static str, width: f32) -> Div {
    div()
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
        .opacity(DISABLED)
        .child(value)
        .child(icon("chevron-down", 12., theme::MUTED))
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
