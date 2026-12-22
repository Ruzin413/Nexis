//! Window chrome: ribbon, sheet grid, status bar and AI chat panel.

pub mod actions;
pub mod ai_settings;
pub mod chat;
mod controls;
pub mod home;
pub mod icons;
pub mod prompt;
pub mod settings;
pub mod shell;
pub mod theme;

pub use actions::{
    BorderChoice, CellVAlign, EditState, FormatCommand, FormatState, MergeChoice, NewShape,
    ParaAlign, SheetCommand, SheetFormat, SlideCommand, SlideState, StyleName, WordCommand,
};
pub use icons::Icons;
pub use shell::{FileCommand, Kind, PdfCommand, PdfFit, PdfSide, PdfState, Shell, ShellEvent};

/// Call once at startup, with `Icons` installed as the asset source.
pub fn init(cx: &mut gpui::App) {
    prompt::bind_keys(cx);
    actions::bind_file_keys(cx);
    settings::bind_keys(cx);
}
