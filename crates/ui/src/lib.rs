//! Window chrome: ribbon, sheet grid, status bar and AI chat panel.

pub mod actions;
pub mod ai_limits;
pub mod ai_more;
pub mod ai_pictures;
pub mod ai_runners;
pub mod ai_settings;
pub mod ai_web;
pub mod asks;
pub mod chat;
mod chat_rules;
pub mod clipboard;
pub mod color_picker;
pub mod colors;
pub mod controls;
pub mod diagram_picker;
pub mod dialog;
pub mod equations;
pub mod fancy_picker;
pub mod fonts;
pub mod frame;
pub mod habits;
pub mod home;
pub mod icons;
mod markdown;
pub mod names;
pub mod outside;
pub mod pane;
pub mod prompt;
mod question;
pub mod readable;
pub mod settings;
pub mod shape_picker;
pub mod shell;
pub mod symbols;
pub mod theme;
pub mod units;
pub mod updates;

pub use actions::{
    BorderChoice, CellVAlign, ChartChoice, EditState, FormatCommand, FormatState, MergeChoice,
    NewShape, ParaAlign, RuleChoice, SheetCommand, SheetFormat, SlideCommand, SlideState,
    StyleName, WordCatalog, WordCommand, WordState,
};
pub use icons::Icons;
pub use shell::{
    FileCommand, Kind, Making, Password, PdfCommand, PdfFit, PdfSide, PdfState, Shell, ShellEvent,
};

/// Call once at startup, with `Icons` installed as the asset source.
pub fn init(cx: &mut gpui::App) {
    prompt::bind_keys(cx);
    actions::bind_file_keys(cx);
    settings::bind_keys(cx);
    ai_runners::bind_keys(cx);
    dialog::bind_keys(cx);
    if cfg!(target_os = "linux") {
        question::use_own(cx);
    }
}
