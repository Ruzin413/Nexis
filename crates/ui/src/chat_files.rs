//! Files the user gives for a chat: a paper clip, what is dropped on the
//! chat, the question what the AI may see of each, and a chip for each one.

use std::path::PathBuf;

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use crate::chat::{Chat, ChatEvent};
use crate::controls::{icon_button, small_button};
use crate::icons::icon;
use crate::theme::{self, rgb};

/// What the AI may see of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileUse {
    LookOnly,
    LookAndText,
}

/// A file given for the chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GivenRow {
    pub id: u64,
    pub name: SharedString,
    pub folder: SharedString,
    /// "look only", or why it could not be read.
    pub note: SharedString,
    pub failed: bool,
    /// The user has to say what it may be used for.
    pub asks: bool,
}

/// A file opened lately, to be given with one click.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    pub name: SharedString,
    pub folder: SharedString,
}

/// What the chat shows of files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesState {
    /// Files can be given here.
    pub can: bool,
    pub given: Vec<GivenRow>,
    pub recent: Vec<RecentRow>,
    /// A question waits for the answer about them.
    pub holds: bool,
}

/// What the user did with files in the chat.
#[derive(Clone, Debug, PartialEq)]
pub enum FileAsk {
    Dropped(Vec<PathBuf>),
    /// One of [`FilesState::recent`].
    Recent(usize),
    /// Ask with the dialog of the system.
    Browse,
    /// The list of recent files is wanted.
    List,
    /// `None` is no.
    Answer(u64, Option<FileUse>),
    TakeOut(u64),
}

impl Chat {
    fn ask_file(&self, ask: FileAsk, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::File(ask));
    }

    /// The paper clip beside the question.
    pub(crate) fn clip_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.state.files.can.then(|| {
            icon_button("give-a-file", "paperclip")
                .flex_none()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clipping = !this.clipping;
                    if this.clipping {
                        this.ask_file(FileAsk::List, cx);
                    }
                    cx.notify();
                }))
        })
    }

    /// The menu of the paper clip: recent files and the dialog.
    pub(crate) fn clip_menu(&self, high: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.clipping || !self.state.files.can {
            return None;
        }
        let row = |id: gpui::ElementId| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
        };
        let recent = self.state.files.recent.iter().enumerate().map(|(i, r)| {
            row(("recent-file", i).into())
                .child(
                    div()
                        .flex_none()
                        .max_w(px(190.))
                        .truncate()
                        .child(r.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme::MUTED))
                        .child(r.folder.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.clipping = false;
                    this.ask_file(FileAsk::Recent(i), cx);
                    cx.notify();
                }))
        });
        let browse = row("browse-file".into())
            .child(icon("folder-open", 12., theme::MUTED))
            .child("Choose a file\u{2026}")
            .on_click(cx.listener(|this, _, _, cx| {
                this.clipping = false;
                this.ask_file(FileAsk::Browse, cx);
                cx.notify();
            }));
        Some(
            div()
                .id("clip-menu")
                .max_h(px((high * 0.45).clamp(60., 260.)))
                .overflow_y_scroll()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .text_size(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .pb_1()
                        .children(recent)
                        .child(browse),
                ),
        )
    }

    /// The files of this chat, over the question.
    pub(crate) fn file_chips(&self, cx: &mut Context<Self>) -> Option<Div> {
        let known = self.state.files.given.iter().filter(|g| !g.asks);
        let chips: Vec<Div> =
            known
                .map(|g| {
                    let id = g.id;
                    let color = if g.failed { theme::BAD } else { theme::MUTED };
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .max_w_full()
                        .px_2()
                        .border_1()
                        .border_color(rgb(if g.failed { theme::BAD } else { theme::BORDER }))
                        .rounded_md()
                        .text_size(px(12.))
                        .child(
                            div()
                                .min_w_0()
                                .map(|d| match g.failed {
                                    // Why is said in full.
                                    true => d.child(format!("{}: {}", g.name, g.note)),
                                    false => d.truncate().child(g.name.clone()),
                                })
                                .when(g.failed, |d| d.text_color(rgb(color))),
                        )
                        .when(!g.failed, |d| {
                            let note = div().flex_none().text_color(rgb(color));
                            d.child(note.child(g.note.clone()))
                        })
                        .child(icon_button(("take-out", id), "x").flex_none().on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.ask_file(FileAsk::TakeOut(id), cx);
                            }),
                        ))
                })
                .collect();
        (!chips.is_empty()).then(|| div().flex().flex_wrap().w_full().gap_1().children(chips))
    }

    /// Whether the AI may see a file, asked once for each.
    pub(crate) fn file_question(&self, cx: &mut Context<Self>) -> Option<Div> {
        let g = self.state.files.given.iter().find(|g| g.asks)?;
        let id = g.id;
        let answer = |how: Option<FileUse>| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.ask_file(FileAsk::Answer(id, how), cx);
            })
        };
        Some(
            div()
                .mx_3()
                .mt_2()
                .p_2()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .child(format!("May the AI use \u{201c}{}\u{201d}?", g.name))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child(format!(
                            "From {}. With \u{201c}Look only\u{201d} its words stay on this PC.",
                            g.folder
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            small_button(("look-only", id), "Look only", true)
                                .on_click(answer(Some(FileUse::LookOnly))),
                        )
                        .child(
                            small_button(("look-and-text", id), "Look and text", false)
                                .on_click(answer(Some(FileUse::LookAndText))),
                        )
                        .child(small_button(("no-file", id), "No", false).on_click(answer(None))),
                ),
        )
    }
}
