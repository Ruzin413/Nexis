//! The File tab: what the file is, new files, those used last, printing and
//! copies in other formats.

use std::path::PathBuf;

use gpui::{
    AnyElement, AnyView, Context, Div, FocusHandle, SharedString, Stateful, Window, div,
    prelude::*, px,
};

use super::{FileCommand, Kind, Shell, ShellEvent, TemplateCommand, enable};
use crate::controls::{heading, muted, small_button};
use crate::dialog::{Dialog, Input, Row};
use crate::home::recent_list;
use crate::icons::icon;
use crate::names::Named;
use crate::settings::Section;
use crate::theme::{self, rgb};

/// What a file says about itself, as the user can change it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileProperties {
    pub title: String,
    pub subject: String,
    pub author: String,
    pub keywords: String,
    pub category: String,
    pub comments: String,
}

/// An earlier version of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionRow {
    pub id: i64,
    /// Such as "Today, 14:05".
    pub when: SharedString,
    pub size: SharedString,
}

/// What the Info page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileInfo {
    pub name: SharedString,
    /// Empty for a file that was never saved.
    pub folder: SharedString,
    /// Such as "Words" and "1,204".
    pub facts: Vec<(SharedString, SharedString)>,
    /// `None`: files of this kind do not have them here.
    pub properties: Option<FileProperties>,
    pub versions: Vec<VersionRow>,
    /// The file has instructions for the AI, which others can read.
    pub instructions: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Info,
    New,
    Open,
    Print,
    Export,
}

/// What the shell keeps for the File tab.
#[derive(Default)]
pub(super) struct FilePart {
    page: Page,
    /// The tab shown before, to go back to.
    from: usize,
    info: FileInfo,
    print: Option<(AnyView, FocusHandle)>,
}

impl Shell {
    /// Answers [`FileCommand::ShowInfo`].
    pub fn set_file_info(&mut self, info: FileInfo, cx: &mut Context<Self>) {
        if self.file_part.info != info {
            self.file_part.info = info;
            cx.notify();
        }
    }

    /// The page for printing: the settings and the preview. It is told about
    /// being opened by [`FileCommand::ShowPrint`].
    pub fn set_print_page(&mut self, view: AnyView, focus: FocusHandle, cx: &mut Context<Self>) {
        self.file_part.print = Some((view, focus));
        cx.notify();
    }

    pub fn shows_print(&self) -> bool {
        self.tab == 0 && self.home.is_none() && self.file_part.page == Page::Print
    }

    /// Opens the page about the file.
    pub fn show_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.show_file_page(Page::Info, window, cx);
    }

    /// Opens the page for printing, as Ctrl+P does.
    pub fn show_print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.show_file_page(Page::Print, window, cx);
    }

    pub(super) fn show_file_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = match page {
            Page::Print if self.file_part.print.is_none() => Page::Info,
            page => page,
        };
        self.file_part.page = page;
        if self.tab != 0 {
            self.file_part.from = self.tab;
            self.tab = 0;
        }
        window.focus(&self.focus, cx);
        match page {
            Page::Info => cx.emit(ShellEvent::File(FileCommand::ShowInfo)),
            Page::Print => {
                cx.emit(ShellEvent::File(FileCommand::ShowPrint));
                if let Some((_, focus)) = &self.file_part.print {
                    window.focus(focus, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Back from the File tab to the document.
    pub(super) fn leave_file_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.file_part.from;
        let there = from != 0 && self.tab_names().iter().any(|t| t.0 == from);
        self.tab = if there { from } else { 1 };
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Esc on the File page. The print page has a use of its own for it.
    pub(super) fn file_page_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let leaves = self.tab == 0 && key == "escape" && self.file_part.page != Page::Print;
        if leaves {
            self.leave_file_page(window, cx);
        }
        leaves
    }

    fn file_entry(
        &self,
        id: &'static str,
        sign: &str,
        label: &'static str,
        on: bool,
        click: Option<super::Click>,
    ) -> Stateful<Div> {
        enable(
            div()
                .id(id)
                .named_as(gpui::Role::Tab, label)
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .when(on, |d| d.bg(gpui::white().opacity(0.25)))
                .child(icon(sign, 18., theme::ON_ACCENT))
                .child(label),
            click,
            gpui::white().opacity(0.15),
        )
    }

    pub(super) fn file_page(&self, cx: &mut Context<Self>) -> Div {
        use super::ribbon::tip;
        let now = self.file_part.page;
        let page = |id, sign, label, page: Page, cx: &mut Context<Self>| {
            let click: super::Click = Box::new(
                cx.listener(move |this, _, window, cx| this.show_file_page(page, window, cx)),
            );
            self.file_entry(id, sign, label, now == page, Some(click))
        };
        let act = |id, sign, label, command: FileCommand, cx: &mut Context<Self>| {
            let click = self.file(command, cx);
            self.file_entry(id, sign, label, false, Some(click))
        };
        let back: super::Click =
            Box::new(cx.listener(|this, _, window, cx| this.leave_file_page(window, cx)));
        let settings: super::Click = Box::new(
            cx.listener(|this, _, window, cx| this.open_settings(Section::General, window, cx)),
        );
        let saves = self.kind != Kind::Pdf;
        let menu = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(200.))
            .py_3()
            .gap_0p5()
            .bg(rgb(self.accent()))
            .text_color(rgb(theme::ON_ACCENT))
            .text_size(px(14.))
            .child(self.file_entry("file-back", "arrow-left", "Back", false, Some(back)))
            .child(div().h_3())
            .child(page("file-info", "info", "Info", Page::Info, cx))
            .child(page("file-new", "plus", "New", Page::New, cx).tooltip(tip(
                "New",
                "Ctrl+N",
                "The keys make an empty file of the same kind at once.",
            )))
            .child(
                page("file-open", "folder-open", "Open", Page::Open, cx)
                    .tooltip(tip("Open", "Ctrl+O", "")),
            )
            .when(saves, |d| {
                let save = act("file-save", "save", "Save", FileCommand::Save, cx);
                let save_as = act(
                    "file-save-as",
                    "copy-plus",
                    "Save As",
                    FileCommand::SaveAs,
                    cx,
                );
                d.child(save.tooltip(tip("Save", "Ctrl+S", "")))
                    .child(save_as.tooltip(tip("Save As", "F12", "")))
            })
            .when(self.file_part.print.is_some(), |d| {
                d.child(
                    page("file-print", "printer", "Print", Page::Print, cx)
                        .tooltip(tip("Print", "Ctrl+P", "")),
                )
            })
            .when(self.kind != Kind::Pdf, |d| {
                d.child(page(
                    "file-export",
                    "external-link",
                    "Export",
                    Page::Export,
                    cx,
                ))
            })
            .child(div().flex_1())
            .child(self.file_entry(
                "file-settings",
                "settings",
                "Settings",
                false,
                Some(settings),
            ));
        let body = match now {
            Page::Print => self
                .file_part
                .print
                .as_ref()
                .map(|(view, _)| div().size_full().child(view.clone()).into_any_element()),
            Page::Info => Some(self.info_page(cx)),
            Page::New => Some(self.new_page(cx)),
            Page::Open => Some(self.open_page(cx)),
            Page::Export => Some(self.export_page(cx)),
        };
        div().flex().flex_1().min_h_0().child(menu).child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(rgb(theme::PANEL))
                .children(body),
        )
    }

    fn page_frame(id: &'static str, title: &'static str) -> Stateful<Div> {
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .px_8()
            .py_6()
            .child(heading(title).text_size(px(22.)))
    }

    fn info_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let info = &self.file_part.info;
        let saved = !info.folder.is_empty();
        let between = std::path::MAIN_SEPARATOR;
        let full = format!(
            "{}{between}{}",
            info.folder.trim_end_matches(between),
            info.name
        );
        let name = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(info.name.clone()).text_size(px(16.)))
            .child(muted(match saved {
                true => info.folder.clone(),
                false => "This file was not saved yet.".into(),
            }))
            .when(saved, |d| {
                d.child(
                    div()
                        .flex()
                        .gap_2()
                        .pt_1()
                        .child(
                            small_button("show-folder", "Show in its folder", false).on_click(
                                self.file(FileCommand::ShowInFolder(PathBuf::from(&full)), cx),
                            ),
                        )
                        .child(small_button("copy-path", "Copy its path", false).on_click(
                            cx.listener(move |_, _, _, cx| {
                                crate::clipboard::write(
                                    cx,
                                    gpui::ClipboardItem::new_string(full.clone()),
                                )
                            }),
                        )),
                )
            });
        let fact = |label: SharedString, value: SharedString| {
            div()
                .flex()
                .gap_4()
                .child(
                    div()
                        .w(px(130.))
                        .flex_none()
                        .text_color(rgb(theme::MUTED))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let facts = info
            .facts
            .iter()
            .map(|(label, value)| fact(label.clone(), value.clone()));
        let properties = info.properties.as_ref().map(|p| {
            let rows = [
                ("Title", &p.title),
                ("Subject", &p.subject),
                ("Author", &p.author),
                ("Keywords", &p.keywords),
                ("Category", &p.category),
                ("Comments", &p.comments),
            ];
            let empty = rows.iter().all(|r| r.1.is_empty());
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(heading("Properties"))
                        .child(small_button("edit-properties", "Change", false).on_click(
                            cx.listener(|this, _, window, cx| this.ask_properties(window, cx)),
                        )),
                )
                .children(
                    rows.into_iter()
                        .filter(|r| !r.1.is_empty())
                        .map(|(label, value)| fact(label.into(), value.clone().into())),
                )
                .when(empty, |d| {
                    d.child(muted("None yet. A title and keywords help to find a file."))
                })
        });
        let versions = info.versions.iter().enumerate().map(|(i, v)| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_2()
                .py_1()
                .rounded_md()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .child(icon("clock", 14., theme::MUTED))
                .child(div().w(px(170.)).child(v.when.clone()))
                .child(div().w(px(70.)).child(muted(v.size.clone())))
                .child(
                    small_button(("version-copy", i), "Open a copy", false).on_click(self.file(
                        FileCommand::OpenVersion {
                            id: v.id,
                            copy: true,
                        },
                        cx,
                    )),
                )
                .child(
                    small_button(("version-back", i), "Go back to it", false).on_click(self.file(
                        FileCommand::OpenVersion {
                            id: v.id,
                            copy: false,
                        },
                        cx,
                    )),
                )
        });
        let versions: Vec<_> = versions.collect();
        let none = versions.is_empty();
        Self::page_frame("info-page", "Info")
            .child(name)
            .child(div().flex().flex_col().gap_1().children(facts))
            .children(properties)
            .when(info.instructions, |d| {
                let remove = FileCommand::RemoveInstructions;
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(heading("Instructions for the AI"))
                        .child(muted(
                            "This file has instructions that you or somebody else wrote for \
                             the AI. Everyone who gets the file can read them.",
                        ))
                        .child(
                            div().flex().child(
                                small_button("remove-instructions", "Remove", false)
                                    .on_click(self.file(remove, cx)),
                            ),
                        ),
                )
            })
            .when(self.kind != Kind::Pdf, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(heading("Earlier versions"))
                        .children(versions)
                        .when(none, |d| {
                            d.child(muted(
                                "Each time you save, Nexis keeps what the file was before. \
                                 It will be listed here.",
                            ))
                        }),
                )
            })
            .into_any_element()
    }

    /// Asks for title, author and so on.
    pub fn ask_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.file_part.info.properties.clone() else {
            return;
        };
        let shell = cx.entity().downgrade();
        let dialog = Dialog::new("Properties")
            .rows([
                Row::new("Title", Input::text("title", p.title)),
                Row::new("Subject", Input::text("subject", p.subject)),
                Row::new("Author", Input::text("author", p.author)),
                Row::new(
                    "Keywords",
                    Input::text("keywords", p.keywords).hint("budget; 2027; school"),
                ),
                Row::new("Category", Input::text("category", p.category)),
                Row::new("Comments", Input::text("comments", p.comments).lines(4)),
            ])
            .on_ok(move |form, _, cx| {
                let text = |id| form.text(id).trim().to_owned();
                let to = FileProperties {
                    title: text("title"),
                    subject: text("subject"),
                    author: text("author"),
                    keywords: text("keywords"),
                    category: text("category"),
                    comments: text("comments"),
                };
                let _ = shell.update(cx, |shell, cx| {
                    shell.file_part.info.properties = Some(to.clone());
                    cx.emit(ShellEvent::File(FileCommand::SetProperties(Box::new(to))));
                    cx.notify();
                });
                Ok(())
            });
        // The dialog asks for the window's layer, which is no part of this.
        window.defer(cx, move |window, cx| {
            dialog.open(window, cx);
        });
    }

    fn new_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let tile = |id, sign: &str, color: u32, title: &'static str, click: super::Click| {
            div()
                .id(id)
                .named(title)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .w(px(170.))
                .h(px(130.))
                .rounded_lg()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .cursor_pointer()
                .hover(move |s| s.border_color(rgb(color)).shadow_md())
                .child(icon(sign, 36., color))
                .child(title)
                .on_click(click)
        };
        let new = |kind| FileCommand::New(kind);
        Self::page_frame("new-page", "New")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(tile(
                        "new-doc",
                        "file-text",
                        theme::WORD,
                        "Blank document",
                        self.file(new(Kind::Word), cx),
                    ))
                    .child(tile(
                        "new-sheet",
                        "sheet",
                        theme::EXCEL,
                        "Blank spreadsheet",
                        self.file(new(Kind::Excel), cx),
                    ))
                    .child(tile(
                        "new-slides",
                        "presentation",
                        theme::POWERPOINT,
                        "Blank presentation",
                        self.file(new(Kind::Presentation), cx),
                    ))
                    .child(tile(
                        "new-from",
                        "copy-plus",
                        theme::MUTED,
                        "From a file of mine",
                        self.file(FileCommand::NewFrom, cx),
                    )),
            )
            .child(muted(
                "\u{201c}From a file of mine\u{201d} opens a copy without a name: \
                 the file itself stays as it is.",
            ))
            .children(
                self.templates
                    .strip
                    .clone()
                    .map(|strip| div().max_w(px(1040.)).child(strip)),
            )
            .into_any_element()
    }

    fn open_page(&self, cx: &mut Context<Self>) -> AnyElement {
        Self::page_frame("open-page", "Open")
            .child(
                div().flex().child(
                    small_button("browse-files", "Choose a file", true)
                        .on_click(self.file(FileCommand::Open, cx)),
                ),
            )
            .child(recent_list(
                &self.recent,
                "Files you open or save will be listed here.",
                |path| ShellEvent::File(FileCommand::OpenPath(PathBuf::from(path.as_ref()))),
                |path| ShellEvent::File(FileCommand::RemoveRecent(PathBuf::from(path.as_ref()))),
                cx,
            ))
            .into_any_element()
    }

    fn export_page(&self, cx: &mut Context<Self>) -> AnyElement {
        Self::page_frame("export-page", "Export")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .p_4()
                    .max_w(px(560.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .child(icon("file-text", 32., theme::PDF))
                    .child(div().flex_1().min_w_0().child(heading("PDF")).child(muted(
                        "Looks the same on every device, and is hard to change.",
                    )))
                    .child(
                        small_button("save-pdf", "Save as PDF", true)
                            .on_click(self.file(FileCommand::SavePdf, cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .p_4()
                    .max_w(px(560.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .child(icon("layout-template", 32., theme::FOCUS))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(heading("Template"))
                            .child(muted(
                                "New files begin as this one is now. It is listed under Templates.",
                            )),
                    )
                    .child(
                        small_button("save-template", "Save as template", true)
                            .on_click(self.file(FileCommand::Template(TemplateCommand::Keep), cx)),
                    ),
            )
            .into_any_element()
    }
}
