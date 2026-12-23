//! The bar above a PDF file: pages, zoom, finding and the side panel.

use std::path::PathBuf;

use gpui::{
    AnyView, App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, SharedString, Stateful,
    Window, div, prelude::*, px,
};

use super::{
    Click, FileCommand, Pane, Shell, ShellEvent, column, enable, group, labelled, tool_button,
};
use crate::actions::Copy;
use crate::controls::{field, muted, small_button};
use crate::icons::icon;
use crate::prompt::{Prompt, SelectAll, Submit, Submitted};
use crate::theme::{self, rgb};

/// The color of the window while a PDF file is shown.
pub const PDF: u32 = theme::PDF;

/// A password on its way to a file; never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password")
    }
}

/// The question for the password of a file.
struct Locked {
    path: PathBuf,
    /// The last answer was wrong.
    again: bool,
    field: Entity<Prompt>,
}

/// What the bar asks the PDF view to do.
#[derive(Clone, Debug, PartialEq)]
pub enum PdfCommand {
    /// Show this page, counted from 1.
    GoTo(usize),
    /// One page forward or back.
    Turn(bool),
    /// Larger or smaller by one step.
    ZoomStep(bool),
    /// 1 is 100 %.
    Zoom(f32),
    Fit(PdfFit),
    /// Show or hide the pages or the outline at the side.
    Side(PdfSide),
    Find(String),
    /// The next match, or the one before.
    FindNext(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfFit {
    Width,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfSide {
    Pages,
    Outline,
}

/// What the PDF view shows, for the bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfState {
    /// Counted from 1.
    pub page: usize,
    pub pages: usize,
    /// 1 is 100 %.
    pub zoom: f32,
    pub fit: Option<PdfFit>,
    pub side: Option<PdfSide>,
    pub has_outline: bool,
    pub has_selection: bool,
    /// Which match is shown, counted from 1, and how many there are.
    pub found: Option<(usize, usize)>,
    /// Pages are still being searched.
    pub searching: bool,
}

/// A Word document that is being made of a PDF file.
#[derive(Clone, Debug, PartialEq)]
pub struct Making {
    /// The name of the PDF file.
    pub name: SharedString,
    pub done: usize,
    pub pages: usize,
}

/// Everything the shell keeps for PDF files.
pub(super) struct PdfPart {
    pub pane: Pane,
    /// Empty while no PDF file is open.
    pub title: SharedString,
    pub state: PdfState,
    page: Entity<Prompt>,
    find: Entity<Prompt>,
    /// The text last sent to be found.
    sought: String,
    locked: Option<Locked>,
    making: Option<Making>,
    /// The button was pressed, though the bar may not show yet.
    is_making: bool,
}

impl PdfPart {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let page = cx.new(|cx| Prompt::search("1", cx));
        let find = cx.new(|cx| Prompt::search("Find in this file", cx));
        cx.observe(&find, |this, find, cx| {
            let text = find.read(cx).text();
            if this.pdf.sought != text {
                this.pdf.sought = text.to_owned();
                cx.emit(ShellEvent::Pdf(PdfCommand::Find(this.pdf.sought.clone())));
            }
        })
        .detach();
        Self {
            pane: Pane::default(),
            title: SharedString::default(),
            state: PdfState::default(),
            page,
            find,
            sought: String::new(),
            locked: None,
            making: None,
            is_making: false,
        }
    }
}

const ZOOMS: [f32; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

pub(super) fn percent(zoom: f32) -> String {
    format!("{:.0}%", zoom * 100.0)
}

impl Shell {
    /// The PDF view: it fills the area under the bar.
    pub fn set_pdf(&mut self, view: AnyView, focus: FocusHandle, cx: &mut Context<Self>) {
        self.pdf.pane.view = Some(view);
        self.pdf.pane.focus = Some(focus);
        cx.notify();
    }

    /// The name of the open PDF file; empty for none.
    pub fn set_pdf_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
        if self.pdf.title != title {
            self.pdf.title = title;
            self.pdf.sought.clear();
            self.pdf.find.update(cx, |find, cx| find.set_text("", cx));
            self.update_chat_document(cx);
            cx.notify();
        }
    }

    pub fn set_pdf_state(&mut self, state: PdfState, cx: &mut Context<Self>) {
        if self.pdf.state == state {
            return;
        }
        let page = state.page.to_string();
        if self.pdf.state.page != state.page {
            self.pdf.page.update(cx, |field, cx| {
                if field.text() != page {
                    field.set_text(&page, cx);
                }
            });
        }
        self.pdf.pane.state = Some(super::EditState {
            has_selection: state.has_selection,
            ..Default::default()
        });
        self.pdf.pane.status = Some(format!("Page {} of {}", state.page, state.pages));
        self.pdf.state = state;
        cx.notify();
    }

    /// Whether a Word document is being made, and how far that is. Without
    /// `shown` there is no bar, as for a file that takes a moment only.
    pub fn set_making(&mut self, on: bool, shown: Option<Making>, cx: &mut Context<Self>) {
        if self.pdf.is_making != on || self.pdf.making != shown {
            (self.pdf.is_making, self.pdf.making) = (on, shown);
            cx.notify();
        }
    }

    /// How far the Word document is, with a button to stop.
    pub(super) fn making_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        const WIDE: f32 = 220.;
        let making = self.pdf.making.as_ref()?;
        let share = making.done.min(making.pages) as f32 / making.pages.max(1) as f32;
        let far = if making.done < making.pages {
            format!("page {} of {}", making.done + 1, making.pages)
        } else {
            "putting the pages together".into()
        };
        let text = format!("Making a Word document of {}: {far}", making.name);
        let track = div()
            .flex_none()
            .w(px(WIDE))
            .h(px(6.))
            .rounded_sm()
            .bg(rgb(theme::HOVER))
            .child(
                div()
                    .h_full()
                    .w(px(WIDE * share))
                    .rounded_sm()
                    .bg(rgb(theme::WORD)),
            );
        let stop = small_button("making-stop", "Cancel", false)
            .on_click(self.file(FileCommand::StopPdfToWord, cx));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .px_3()
                .py_1p5()
                .bg(rgb(theme::SURFACE))
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .child(div().min_w_0().truncate().child(text))
                .child(track)
                .child(stop),
        )
    }

    /// Puts the keyboard in the find box, ready to type over what is there.
    pub fn focus_pdf_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = 1;
        let focus = self.pdf.find.focus_handle(cx);
        window.focus(&focus, cx);
        focus.dispatch_action(&SelectAll, window, cx);
        cx.notify();
    }

    fn pdf_click(&self, command: PdfCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Pdf(command.clone()));
            cx.notify();
        }))
    }

    pub(super) fn pdf_zooms(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let now = percent(self.pdf.state.zoom);
        let entry = |(i, zoom): (usize, &f32)| {
            let label = percent(*zoom);
            enable(
                div()
                    .id(("pdf-zoom", i))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(label == now, |d| d.bg(rgb(theme::HOVER)))
                    .child(label),
                Some(self.pdf_click(PdfCommand::Zoom(*zoom), cx)),
                rgb(theme::HOVER),
            )
        };
        ZOOMS.iter().enumerate().map(entry).collect()
    }

    fn pdf_field(&self, field: &Entity<Prompt>, width: f32, window: &Window, cx: &App) -> Div {
        let focused = field.focus_handle(cx).is_focused(window);
        div()
            .w(px(width))
            .px_1p5()
            .py_0p5()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
            .rounded_sm()
            .bg(rgb(theme::SURFACE))
            .child(field.clone())
    }

    pub(super) fn pdf_ribbon(&self, bar: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let state = self.pdf.state.clone();
        let pages = group(
            "Pages",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .capture_action(cx.listener(|this, _: &Submit, window, cx| {
                            let typed = this.pdf.page.read(cx).text().trim().parse::<usize>();
                            let pages = this.pdf.state.pages.max(1);
                            let page = typed.unwrap_or(this.pdf.state.page).clamp(1, pages);
                            let field = this.pdf.page.clone();
                            field.update(cx, |f, cx| f.set_text(&page.to_string(), cx));
                            cx.emit(ShellEvent::Pdf(PdfCommand::GoTo(page)));
                            this.focus_editor(window, cx);
                            cx.stop_propagation();
                        }))
                        .child("Page")
                        .child(
                            // The first click selects the number, so that
                            // typing replaces it.
                            self.pdf_field(&self.pdf.page, 52., window, cx)
                                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                                    let focus = this.pdf.page.focus_handle(cx);
                                    if !focus.is_focused(window) {
                                        window.focus(&focus, cx);
                                        focus.dispatch_action(&SelectAll, window, cx);
                                        cx.stop_propagation();
                                    }
                                })),
                        )
                        .child(format!("of {}", state.pages)),
                )
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(labelled(
                            "pdf-back",
                            "arrow-left",
                            "Back",
                            (state.page > 1).then(|| self.pdf_click(PdfCommand::Turn(false), cx)),
                        ))
                        .child(labelled(
                            "pdf-next",
                            "chevron-right",
                            "Next",
                            (state.page < state.pages)
                                .then(|| self.pdf_click(PdfCommand::Turn(true), cx)),
                        )),
                ),
        );
        let fit = |id, name, label, fit: PdfFit, cx: &mut Context<Self>| {
            labelled(
                id,
                name,
                label,
                Some(self.pdf_click(PdfCommand::Fit(fit), cx)),
            )
            .when(state.fit == Some(fit), |d| d.bg(rgb(theme::PRESSED)))
        };
        let zoom = group(
            "Zoom",
            div()
                .flex()
                .gap_2()
                .child(
                    column()
                        .gap_1()
                        .child(self.picker(
                            "pdf-percent",
                            percent(state.zoom),
                            72.,
                            super::Menu::PdfZoom,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .gap_1()
                                .child(tool_button(
                                    "pdf-smaller",
                                    "minus",
                                    Some(self.pdf_click(PdfCommand::ZoomStep(false), cx)),
                                ))
                                .child(tool_button(
                                    "pdf-larger",
                                    "plus",
                                    Some(self.pdf_click(PdfCommand::ZoomStep(true), cx)),
                                )),
                        ),
                )
                .child(
                    column()
                        .gap_0p5()
                        .child(fit(
                            "pdf-width",
                            "rectangle-horizontal",
                            "Page width",
                            PdfFit::Width,
                            cx,
                        ))
                        .child(fit(
                            "pdf-whole",
                            "file-text",
                            "Whole page",
                            PdfFit::Page,
                            cx,
                        )),
                ),
        );
        let side = |id, name, label, side: PdfSide, there: bool, cx: &mut Context<Self>| {
            let click = there.then(|| self.pdf_click(PdfCommand::Side(side), cx));
            labelled(id, name, label, click)
                .when(state.side == Some(side), |d| d.bg(rgb(theme::PRESSED)))
        };
        let panel = group(
            "Side panel",
            column()
                .gap_0p5()
                .child(side(
                    "pdf-pages",
                    "image",
                    "Pages",
                    PdfSide::Pages,
                    true,
                    cx,
                ))
                .child(side(
                    "pdf-outline",
                    "list",
                    "Outline",
                    PdfSide::Outline,
                    state.has_outline,
                    cx,
                )),
        );
        let copy = group(
            "Clipboard",
            labelled(
                "pdf-copy",
                "copy",
                "Copy",
                self.send(Copy, |s| s.has_selection),
            ),
        );
        let count = match state.found {
            _ if self.pdf.sought.trim().is_empty() => String::new(),
            Some((_, 0)) | None if state.searching => "Searching\u{2026}".into(),
            Some((_, 0)) | None => "Not found".into(),
            Some((at, count)) => {
                let more = if state.searching { "+" } else { "" };
                format!("{at} of {count}{more}")
            }
        };
        let some = state.found.is_some_and(|(_, count)| count > 0);
        let find = group(
            "Find",
            column()
                .gap_1()
                .capture_action(cx.listener(|_, _: &Submit, _, cx| {
                    cx.emit(ShellEvent::Pdf(PdfCommand::FindNext(true)));
                    cx.stop_propagation();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(icon("search", 14., theme::MUTED))
                        .child(self.pdf_field(&self.pdf.find, 190., window, cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(labelled(
                            "pdf-found-back",
                            "arrow-left",
                            "Previous",
                            some.then(|| self.pdf_click(PdfCommand::FindNext(false), cx)),
                        ))
                        .child(labelled(
                            "pdf-found-next",
                            "chevron-right",
                            "Next",
                            some.then(|| self.pdf_click(PdfCommand::FindNext(true), cx)),
                        ))
                        .child(
                            div()
                                .pl_1()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme::MUTED))
                                .child(count),
                        ),
                ),
        );
        let edit = small_button("pdf-to-word", "Edit as a Word document", true);
        let edit = if self.pdf.is_making || state.pages == 0 {
            edit.opacity(super::DISABLED).cursor_default()
        } else {
            edit.on_click(self.file(FileCommand::PdfToWord, cx))
        };
        let edit = group("Change it", column().py_1p5().child(edit));
        bar.child(edit)
            .child(panel)
            .child(pages)
            .child(zoom)
            .child(copy)
            .child(find)
    }

    /// Asks for the password of a file; the answer is a
    /// [`FileCommand::Unlock`].
    pub fn ask_pdf_password(
        &mut self,
        path: PathBuf,
        again: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = cx.new(|cx| Prompt::masked("Password", cx));
        cx.subscribe(&field, |this, _, sent: &Submitted, cx| {
            if let Some(locked) = this.pdf.locked.take() {
                let password = Password(sent.0.clone());
                let command = FileCommand::Unlock(locked.path, password);
                cx.emit(ShellEvent::File(command));
                cx.notify();
            }
        })
        .detach();
        window.focus(&field.focus_handle(cx), cx);
        self.pdf.locked = Some(Locked { path, again, field });
        cx.notify();
    }

    fn forget_pdf_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pdf.locked = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// The card that asks for a password, over everything else.
    pub(super) fn pdf_password(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let locked = self.pdf.locked.as_ref()?;
        let name = locked.path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let prompt = locked.field.clone();
        let card = div()
            .w(px(420.))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .shadow_md()
            .bg(rgb(theme::SURFACE))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{name} is protected with a password")),
            )
            .child(if locked.again {
                div()
                    .text_color(rgb(theme::BAD))
                    .child("That password does not open the file. Try again.")
            } else {
                muted("Enter the password to open it. Nexis does not keep it.")
            })
            .child(div().flex().child(field(locked.field.clone())))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(small_button("pdf-unlock-cancel", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| this.forget_pdf_password(window, cx)),
                    ))
                    .child(
                        small_button("pdf-unlock", "Open", true)
                            .on_click(move |_, _, cx| prompt.update(cx, |p, cx| p.submit(cx))),
                    ),
            );
        Some(
            div()
                .id("pdf-password")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(theme::SURFACE).alpha(0.7))
                .occlude()
                .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        this.forget_pdf_password(window, cx);
                    }
                }))
                .child(card),
        )
    }

    pub(super) fn pdf_area(&self) -> Stateful<Div> {
        let area = div().id("pdf-area").flex_1().min_w_0().h_full();
        match &self.pdf.pane.view {
            Some(view) => area.child(view.clone()),
            None => area.bg(rgb(theme::CANVAS)),
        }
    }
}
