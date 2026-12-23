//! Start page: asks what the user wants to work on.

use gpui::{
    AnyView, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    SharedString, Window, div, img, prelude::*, px,
};

use crate::icons::{LOGO, icon};
use crate::names::Named;
use crate::prompt::{Prompt, Submitted};
use crate::shell::Kind;
use crate::theme::{self, rgb};

/// Start a new file, with an optional first request for the AI.
pub struct Start {
    pub kind: Kind,
    pub request: Option<String>,
}

/// A file in the recent list.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    /// The full path, as the app gave it.
    pub path: SharedString,
    pub name: SharedString,
    pub folder: SharedString,
    /// Such as "5 min ago".
    pub when: SharedString,
    /// The file is not there any more.
    pub missing: bool,
}

/// Unsaved work left by a session that ended without closing properly.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryRow {
    pub id: usize,
    pub name: SharedString,
    /// Such as "Unsaved changes from 5 min ago".
    pub detail: SharedString,
}

/// What the user picked on the start page.
pub enum HomeEvent {
    Start(Start),
    Open,
    OpenRecent(SharedString),
    RemoveRecent(SharedString),
    Restore(usize),
    DiscardRecovery(usize),
    /// Open the settings page.
    Settings,
}

pub struct Home {
    prompt: Entity<Prompt>,
    recent: Vec<RecentRow>,
    recoveries: Vec<RecoveryRow>,
    /// Some templates, drawn by the app.
    strip: Option<AnyView>,
}

impl EventEmitter<HomeEvent> for Home {}

impl Focusable for Home {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.focus_handle(cx)
    }
}

impl Home {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prompt =
            cx.new(|cx| Prompt::new("Describe it, like \"a monthly budget spreadsheet\"...", cx));
        cx.subscribe(&prompt, |_, _, Submitted(text), cx| {
            cx.emit(HomeEvent::Start(Start {
                kind: kind_for(text),
                request: Some(text.clone()),
            }));
        })
        .detach();
        cx.observe(&prompt, |_, _, cx| cx.notify()).detach();
        Self {
            prompt,
            recent: Vec::new(),
            recoveries: Vec::new(),
            strip: None,
        }
    }

    pub fn set_strip(&mut self, strip: Option<AnyView>, cx: &mut Context<Self>) {
        self.strip = strip;
        cx.notify();
    }

    pub fn set_lists(
        &mut self,
        recent: Vec<RecentRow>,
        recoveries: Vec<RecoveryRow>,
        cx: &mut Context<Self>,
    ) {
        if self.recent != recent || self.recoveries != recoveries {
            self.recent = recent;
            self.recoveries = recoveries;
            cx.notify();
        }
    }

    fn card(
        &self,
        // `None` opens a file.
        kind: Option<Kind>,
        image: &str,
        color: u32,
        title: &'static str,
        detail: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(title)
            .named(title)
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .w(px(200.))
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(icon(image, 40., color))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(detail),
            )
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(color)).shadow_md())
            .on_click(cx.listener(move |_, _, _, cx| match kind {
                Some(kind) => cx.emit(HomeEvent::Start(Start {
                    kind,
                    request: None,
                })),
                None => cx.emit(HomeEvent::Open),
            }))
    }

    fn ask(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.prompt.focus_handle(cx).is_focused(window);
        let can_send = !self.prompt.read(cx).is_empty();
        div()
            .flex()
            .items_end()
            .gap_2()
            .w(px(632.))
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(theme::SURFACE))
            .child(div().flex_1().min_w_0().child(self.prompt.clone()))
            .child(
                div()
                    .id("start")
                    .p_1()
                    .rounded_md()
                    .when(can_send, |d| {
                        d.bg(rgb(theme::FOCUS))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prompt.update(cx, |p, cx| p.submit(cx))
                            }))
                    })
                    .child(icon(
                        "send-horizontal",
                        16.,
                        if can_send {
                            theme::ON_FOCUS
                        } else {
                            theme::MUTED
                        },
                    )),
            )
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .px_4()
            .gap_4()
            .child(self.card(
                Some(Kind::Word),
                "file-text",
                theme::WORD,
                "Document",
                "Letters, reports, notes",
                cx,
            ))
            .child(self.card(
                Some(Kind::Excel),
                "sheet",
                theme::EXCEL,
                "Spreadsheet",
                "Budgets, lists, formulas",
                cx,
            ))
            .child(self.card(
                Some(Kind::Presentation),
                "presentation",
                theme::POWERPOINT,
                "Presentation",
                "Slides, talks, lessons",
                cx,
            ))
            .child(self.card(
                None,
                "folder-open",
                theme::FOCUS,
                "Open a file",
                "Word, Excel, PowerPoint, PDF",
                cx,
            ));
        let settings = div()
            .id("home-settings")
            .named("Settings")
            .absolute()
            .top_3()
            .right_4()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::Settings)))
            .child(icon("settings", 16., theme::TEXT))
            .child("Settings");
        let page = div()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(theme::PANEL))
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .pt(px(48.))
            .pb_8()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(img(LOGO).size(px(56.)))
                    .child(
                        div()
                            .text_size(px(34.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Nexis"),
                    ),
            )
            .child(
                div()
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("What do you want to work on?"),
            )
            .child(self.ask(window, cx))
            .child(cards)
            .when(!self.recoveries.is_empty(), |d| {
                d.child(self.recovery_list(cx))
            })
            .children(
                self.strip
                    .clone()
                    .map(|strip| div().w_full().max_w(px(828.)).px_4().child(strip)),
            )
            .child(recent_list(
                &self.recent,
                "Files you open will be listed here.",
                HomeEvent::OpenRecent,
                HomeEvent::RemoveRecent,
                cx,
            ));
        div().relative().size_full().child(page).child(settings)
    }
}

impl Home {
    fn recovery_list(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w(px(632.))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::WARN_BORDER))
            .bg(rgb(theme::WARN))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Recover unsaved work"),
            )
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .child("Nexis closed before this work was saved."),
            )
            .children(self.recoveries.iter().map(|r| {
                let id = r.id;
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon("rotate-ccw", 16., theme::TEXT))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(r.name.clone())
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::MUTED))
                                    .child(r.detail.clone()),
                            ),
                    )
                    .child(
                        text_button(("restore", id), "Restore", true).on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Restore(id))),
                        ),
                    )
                    .child(text_button(("discard", id), "Discard", false).on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::DiscardRecovery(id))),
                    ))
            }))
    }
}

/// A small button with a label; `primary` fills it with the accent.
pub fn text_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    primary: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .border_1()
        .border_color(rgb(if primary { theme::FOCUS } else { theme::BORDER }))
        .bg(rgb(if primary {
            theme::FOCUS
        } else {
            theme::SURFACE
        }))
        .text_color(rgb(if primary {
            theme::ON_FOCUS
        } else {
            theme::TEXT
        }))
        .hover(|s| s.opacity(0.85))
        .named(label)
        .child(label)
}

/// The recent-file list, shared by the start page and the File page.
pub fn recent_list<V: EventEmitter<E> + 'static, E: 'static>(
    rows: &[RecentRow],
    empty: &'static str,
    open: impl Fn(SharedString) -> E + Clone + 'static,
    remove: impl Fn(SharedString) -> E + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let list = div()
        .w(px(632.))
        .pt_4()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().font_weight(FontWeight::SEMIBOLD).child("Recent"));
    if rows.is_empty() {
        return list.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_color(rgb(theme::MUTED))
                .child(icon("history", 14., theme::MUTED))
                .child(empty),
        );
    }
    list.children(rows.iter().enumerate().map(|(i, row)| {
        let path = row.path.clone();
        let open = open.clone();
        let remove = remove.clone();
        let remove_path = row.path.clone();
        let (image, color) = look_of(&row.name);
        let detail = if row.missing {
            format!("Not found: {}", row.folder)
        } else {
            format!("{}  ·  {}", row.when, row.folder)
        };
        div()
            .id(("recent", i))
            .named_as(gpui::Role::ListItem, row.name.clone())
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(open(path.clone()))))
            .child(icon(
                image,
                20.,
                if row.missing { theme::MUTED } else { color },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(row.missing, |d| d.text_color(rgb(theme::MUTED)))
                    .child(div().truncate().child(row.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(theme::MUTED))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .id(("remove-recent", i))
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::BORDER)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(remove(remove_path.clone()))
                    }))
                    .child(icon("x", 14., theme::MUTED)),
            )
    }))
}

/// Icon and colour for a file, by the end of its name.
fn look_of(name: &str) -> (&'static str, u32) {
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let is = |known: &str| ext.eq_ignore_ascii_case(known);
    if is("pdf") {
        ("file-text", crate::shell::PDF)
    } else if is("docx") {
        ("file-text", theme::WORD)
    } else if is("pptx") {
        ("presentation", theme::POWERPOINT)
    } else {
        ("sheet", theme::EXCEL)
    }
}

/// Until the AI chooses, a request that names a spreadsheet or slides
/// opens one.
fn kind_for(request: &str) -> Kind {
    const SHEET: [&str; 7] = [
        "spreadsheet",
        "excel",
        "xlsx",
        "sheet",
        "budget",
        "formula",
        "invoice",
    ];
    const SLIDES: [&str; 5] = ["presentation", "powerpoint", "pptx", "slide", "deck"];
    let request = request.to_lowercase();
    if SLIDES.iter().any(|word| request.contains(word)) {
        return Kind::Presentation;
    }
    if SHEET.iter().any(|word| request.contains(word)) {
        Kind::Excel
    } else {
        Kind::Word
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recent_file_looks_like_its_kind() {
        assert_eq!(look_of("Report.PDF"), ("file-text", crate::shell::PDF));
        assert_eq!(look_of("a.pdf.docx").1, theme::WORD);
        assert_eq!(look_of("talk.pptx").0, "presentation");
        assert_eq!(look_of("Book1").0, "sheet");
    }

    #[test]
    fn request_picks_the_editor() {
        assert!(kind_for("A monthly BUDGET please") == Kind::Excel);
        assert!(kind_for("make an Excel file of my stock") == Kind::Excel);
        assert!(kind_for("write a letter to my landlord") == Kind::Word);
        assert!(kind_for("नमस्ते") == Kind::Word);
        assert!(kind_for("Slides for my talk on rivers") == Kind::Presentation);
        assert!(kind_for("a PowerPoint deck") == Kind::Presentation);
    }
}
