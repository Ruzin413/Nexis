//! The one way to the clipboard. With `NEXIS_CLIPBOARD=own` in the environment
//! what is copied stays inside this program: tests press Copy and Paste
//! without touching what the user has copied.

use std::cell::RefCell;
use std::sync::LazyLock;

use gpui::{App, ClipboardItem};

static OWN: LazyLock<bool> =
    LazyLock::new(|| std::env::var("NEXIS_CLIPBOARD").is_ok_and(|v| v == "own"));

thread_local! {
    // All windows are of one thread.
    static KEPT: RefCell<Option<ClipboardItem>> = const { RefCell::new(None) };
}

/// Whether the clipboard of the PC is left alone.
pub fn is_own() -> bool {
    *OWN
}

pub fn read(cx: &App) -> Option<ClipboardItem> {
    if is_own() {
        KEPT.with_borrow(Clone::clone)
    } else {
        cx.read_from_clipboard()
    }
}

pub fn write(cx: &App, item: ClipboardItem) {
    if is_own() {
        KEPT.set(Some(item));
    } else {
        cx.write_to_clipboard(item);
    }
}
