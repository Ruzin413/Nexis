//! The logo and Lucide icons (ISC licence, see `icons/LICENSE`), embedded in
//! the program.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Styled, Svg, px, svg};

use crate::theme::rgb;

pub struct Icons;

/// Asset path of the Nexis logo, for `gpui::img`.
pub const LOGO: &str = "nexis.png";

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn bytes(path: &str) -> Option<&'static [u8]> {
            match path {
                LOGO => Some(include_bytes!("../../../assets/brand/nexis-192.png")),
                $(concat!("icons/", $name, ".svg") => {
                    Some(include_bytes!(concat!("../icons/", $name, ".svg")))
                })*
                _ => None,
            }
        }
    };
}

icons!(
    "funnel",
    "chart-column",
    "chart-bar",
    "chart-line",
    "chart-pie",
    "chart-scatter",
    "arrow-down-a-z",
    "arrow-down-z-a",
    "table-cells-merge",
    "table-cells-split",
    "rows-3",
    "columns-3",
    "message-square-plus",
    "superscript",
    "list-checks",
    "snowflake",
    "tag",
    "layout-template",
    "pen-line",
    "paint-bucket",
    "send-to-back",
    "bring-to-front",
    "rectangle-rounded",
    "rectangle-horizontal",
    "minus",
    "circle",
    "eye-off",
    "copy-plus",
    "play",
    "presentation",
    "align-top",
    "align-middle",
    "align-bottom",
    "wrap-text",
    "borders",
    "align-center",
    "align-justify",
    "align-left",
    "align-right",
    "arrow-left",
    "arrow-right",
    "bold",
    "check",
    "chevron-down",
    "chevron-right",
    "clipboard-paste",
    "copy",
    "external-link",
    "file-text",
    "font-color",
    "font-grow",
    "font-shrink",
    "folder-open",
    "highlighter",
    "history",
    "house",
    "image",
    "indent-less",
    "indent-more",
    "italic",
    "line-spacing",
    "list",
    "list-ordered",
    "list-tree",
    "message-square",
    "paintbrush",
    "panel-right",
    "paperclip",
    "percent",
    "plus",
    "printer",
    "redo-2",
    "rotate-ccw",
    "save",
    "scissors",
    "search",
    "send-horizontal",
    "settings",
    "sheet",
    "sigma",
    "sparkles",
    "square",
    "strikethrough",
    "table",
    "trash-2",
    "type",
    "underline",
    "undo-2",
    "x",
);

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn icon(name: &str, size: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
