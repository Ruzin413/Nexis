//! The clipboard, as the program around this view gives it. By itself it is
//! the one of the PC.

use std::sync::Arc;

use ed_html::{Block, Content};
use ed_model::sheet::Workbook;
use gpui::{App, ClipboardItem, Global};

#[derive(Clone, Copy)]
pub struct Clipboard {
    pub read: fn(&App) -> Option<ClipboardItem>,
    pub write: fn(&App, ClipboardItem),
    pub read_all: fn(&App) -> Found,
    /// Text and `HTML Format`. The number is told again by `read_all`.
    /// The workbook is what [`crate::Book::part`] gives, for others of ours.
    pub write_all: fn(&App, ClipboardItem, Option<Vec<u8>>, Option<Workbook>) -> u64,
}

/// All that is on the clipboard.
#[derive(Default)]
pub struct Found {
    pub item: Option<ClipboardItem>,
    /// With the head it has there.
    pub html: Option<Vec<u8>>,
    /// Excel's `XML Spreadsheet`.
    pub sheet: Option<String>,
    /// The number of the last copy here, when it is still that.
    pub ours: Option<u64>,
    /// The cells with all that belongs to them, copied from another workbook.
    pub part: Option<Arc<Workbook>>,
}

impl Found {
    /// Cells, or text with a look, of another program.
    pub(crate) fn content(&self) -> Option<Content> {
        let table = self.sheet.as_deref().and_then(ed_html::read_sheet);
        if let Some(table) = table {
            return Some(Content {
                blocks: vec![Block::Table(table)],
                ..Content::default()
            });
        }
        let page = ed_html::unwrap(self.html.as_ref()?)?;
        // Pictures cannot be in cells.
        let content = ed_html::read(&page, &mut |_| None);
        (!content.is_empty()).then_some(content)
    }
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

pub(crate) fn read_all(cx: &App) -> Found {
    match cx.try_global::<Clipboard>() {
        Some(own) => (own.read_all)(cx),
        None => Found {
            item: cx.read_from_clipboard(),
            // It is told by its text.
            ours: Some(0),
            ..Found::default()
        },
    }
}

pub(crate) fn write_all(
    cx: &App,
    item: ClipboardItem,
    html: Option<Vec<u8>>,
    part: Option<Workbook>,
) -> u64 {
    match cx.try_global::<Clipboard>() {
        Some(own) => (own.write_all)(cx, item, html, part),
        None => {
            cx.write_to_clipboard(item);
            0
        }
    }
}
