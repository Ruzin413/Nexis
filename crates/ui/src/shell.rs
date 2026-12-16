//! The main window: title strip, ribbon, document area, status bar, chat.

use gpui::{
    Action, AnyEntity, AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, Hsla, MouseButton, Stateful, Window, div, prelude::*, px, rgb,
};

use crate::actions::{AutoSum, Bold, Copy, Cut, EditState, Italic, Paste, Percent, Redo, Undo};
use crate::chat::{Chat, ChatEvent};
use crate::home::{Home, Start};
use crate::icons::icon;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Excel,
}

/// What the shell tells the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// The Word page or the spreadsheet is now shown.
    KindChanged(Kind),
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
        };
        match kind {
            Some(kind) => shell.set_kind(kind, cx),
            None => shell.go_home(window, cx),
        }
        shell
    }

    fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = cx.new(Home::new);
        cx.subscribe_in(&home, window, |this, _, start: &Start, window, cx| {
            this.home = None;
            this.tab = 1;
            this.chat_open = true;
            this.set_kind(start.kind, cx);
            // A typed request goes on in the chat; a new file starts typing.
            if start.request.is_some() || !this.focus_editor(window, cx) {
                window.focus(&this.chat.focus_handle(cx), cx);
            }
            this.chat.update(cx, |chat, cx| {
                chat.new_chat(cx);
                if let Some(request) = &start.request {
                    chat.send(request, cx);
                }
            });
        })
        .detach();
        window.focus(&home.focus_handle(cx), cx);
        self.home = Some(home);
        cx.notify();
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
        // The Word chat has no editing tools yet, so it offers no edits.
        let (name, suggestions, can_edit) = match kind {
            Kind::Word => (
                "Document1",
                [
                    "Summarise this document",
                    "What are the main points?",
                    "Which sentences are unclear?",
                ],
                false,
            ),
            Kind::Excel => (
                "Book1",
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
        cx.emit(ShellEvent::KindChanged(kind));
        cx.notify();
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
                    .child(
                        on_accent("home", "house")
                            .on_click(cx.listener(|this, _, window, cx| this.go_home(window, cx))),
                    )
                    .child(command("save", "save", None))
                    .child(command("undo", "undo-2", self.send(Undo, |s| s.can_undo)))
                    .child(command("redo", "redo-2", self.send(Redo, |s| s.can_redo))),
            )
            .child(match self.kind {
                Kind::Word => "Document1",
                Kind::Excel => "Book1",
            })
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if i == 0 {
                            return this.go_home(window, cx);
                        }
                        this.tab = i;
                        cx.notify();
                    }))
            }))
    }

    fn ribbon(&self) -> Div {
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
        // Character formatting exists only for cells so far.
        let cells = self.kind == Kind::Excel;
        let bar = bar.child(clipboard).child(font_group(
            self.send(Bold, |_| true).filter(|_| cells),
            self.send(Italic, |_| true).filter(|_| cells),
        ));
        match self.kind {
            Kind::Word => bar
                .child(group(
                    "Paragraph",
                    column()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .gap_0p5()
                                .child(tool("bullets", "list"))
                                .child(tool("numbers", "list-ordered")),
                        )
                        .child(alignment().child(tool("justify", "align-justify"))),
                ))
                .child(group(
                    "Styles",
                    div()
                        .flex()
                        .gap_1()
                        .child(style_card("normal", "Normal", 13., theme::TEXT, true))
                        .child(style_card("h1", "Heading 1", 17., theme::WORD, false))
                        .child(style_card("h2", "Heading 2", 15., theme::WORD, false))
                        .child(style_card("title", "Title", 19., theme::TEXT, false)),
                ))
                .child(group("Editing", labelled("find", "search", "Find", None))),
            Kind::Excel => bar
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

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .bg(rgb(theme::SURFACE));
        if let Some(home) = &self.home {
            return root.child(home.clone());
        }
        let body = div().flex().flex_1().min_h_0();
        let body = match self.kind {
            Kind::Word => body.child(self.page()),
            Kind::Excel => body.child(self.sheet(cx)),
        };
        root.child(self.title_strip(cx))
            .child(self.tabs(cx))
            .child(self.ribbon())
            .child(body.when(self.chat_open, |d| d.child(self.chat.clone())))
            .child(self.status())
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
        // Every paragraph is Normal; the other styles cannot be applied yet.
        .when(!active, |d| d.opacity(DISABLED))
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
