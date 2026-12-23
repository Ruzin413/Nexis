//! The clipboard, as the program around this view gives it. By itself it is
//! the one of the PC.

use gpui::{App, ClipboardItem, Global};

#[derive(Clone, Copy)]
pub struct Clipboard {
    pub read: fn(&App) -> Option<ClipboardItem>,
    pub write: fn(&App, ClipboardItem),
}

impl Global for Clipboard {}

pub(crate) fn read(cx: &App) -> Option<ClipboardItem> {
    match cx.try_global::<Clipboard>() {
        Some(own) => (own.read)(cx),
        None => cx.read_from_clipboard(),
    }
}

pub(crate) fn write(cx: &App, item: ClipboardItem) {
    match cx.try_global::<Clipboard>() {
        Some(own) => (own.write)(cx, item),
        None => cx.write_to_clipboard(item),
    }
}
