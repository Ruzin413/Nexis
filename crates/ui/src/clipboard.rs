//! The one way to the clipboard. With `NEXIS_CLIPBOARD=own` in the environment
//! what is copied stays inside this program: tests press Copy and Paste
//! without touching what the user has copied. With the name of a folder there
//! the files in it are the clipboard, to look at what is copied and to paste
//! what other programs gave.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;

use gpui::{App, ClipboardItem};

#[cfg(windows)]
#[path = "clipboard/windows.rs"]
mod system;

#[path = "clipboard/folder.rs"]
mod folder;

/// What is copied, in every form that others can read.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    /// Text, pictures and files, as GPUI knows them.
    pub item: ClipboardItem,
    /// `HTML Format`, with its head.
    pub html: Option<Vec<u8>>,
    /// Excel's `XML Spreadsheet`.
    pub sheet: Option<String>,
    /// A picture as PNG, and the same as a bitmap without the head of a file,
    /// for programs that know nothing else.
    pub picture: Option<(Vec<u8>, Vec<u8>)>,
}

impl Default for Copied {
    fn default() -> Self {
        Copied {
            item: ClipboardItem {
                entries: Vec::new(),
            },
            html: None,
            sheet: None,
            picture: None,
        }
    }
}

enum Whose {
    /// Of the PC.
    Everybody,
    Own,
    Folder(PathBuf),
}

static WHOSE: LazyLock<Whose> = LazyLock::new(|| match std::env::var("NEXIS_CLIPBOARD") {
    Ok(v) if v == "own" => Whose::Own,
    Ok(v) if !v.is_empty() => Whose::Folder(v.into()),
    _ => Whose::Everybody,
});

thread_local! {
    // All windows are of one thread.
    static KEPT: RefCell<Option<Copied>> = const { RefCell::new(None) };
    /// How many times something was copied here.
    static COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Whether the clipboard of the PC is left alone.
pub fn is_own() -> bool {
    !matches!(*WHOSE, Whose::Everybody)
}

/// Whether nobody else, not even another window, sees what is copied.
pub fn is_private() -> bool {
    matches!(*WHOSE, Whose::Own)
}

pub fn read(cx: &App) -> Option<ClipboardItem> {
    match &*WHOSE {
        Whose::Own => KEPT.with_borrow(|k| k.as_ref().map(|k| k.item.clone())),
        Whose::Folder(f) => Some(with_mark(folder::read(f)?.item)),
        Whose::Everybody => cx.read_from_clipboard().map(with_mark),
    }
}

/// Everything that is there, also what only Office and browsers give.
pub fn read_all(cx: &App) -> Option<Copied> {
    match &*WHOSE {
        Whose::Own => KEPT.with_borrow(|k| {
            k.clone().map(|k| Copied {
                item: item_for_gpui(&k),
                ..k
            })
        }),
        Whose::Folder(f) => {
            let copied = folder::read(f)?;
            let item = with_mark(copied.item);
            Some(Copied { item, ..copied })
        }
        Whose::Everybody => {
            let item = cx.read_from_clipboard().map(with_mark);
            #[cfg(windows)]
            let (html, sheet) = system::read();
            #[cfg(not(windows))]
            let (html, sheet) = (None, None);
            if item.is_none() && html.is_none() {
                return None;
            }
            let mut copied = Copied {
                html,
                sheet,
                ..Copied::default()
            };
            if let Some(item) = item {
                copied.item = item;
            }
            Some(copied)
        }
    }
}

pub fn write(cx: &App, item: ClipboardItem) {
    write_all(
        cx,
        Copied {
            item,
            ..Copied::default()
        },
    );
}

/// Returns a number that [`ours`] tells again.
pub fn write_all(cx: &App, copied: Copied) -> u64 {
    match &*WHOSE {
        Whose::Own => {}
        Whose::Folder(f) => folder::write(f, &copied),
        Whose::Everybody => {
            let more = copied.html.is_some() || copied.picture.is_some();
            #[cfg(windows)]
            let done = more && system::write(&copied);
            #[cfg(not(windows))]
            let done = false;
            let _ = more;
            if !done {
                cx.write_to_clipboard(item_for_gpui(&copied));
            }
        }
    }
    // The bitmap was for others, and is large.
    let picture = copied.picture.map(|(png, _)| (png, Vec::new()));
    KEPT.set(Some(Copied { picture, ..copied }));
    COUNT.set(COUNT.get() + 1);
    COUNT.get()
}

/// GPUI takes a picture where there is no text to give.
fn item_for_gpui(copied: &Copied) -> ClipboardItem {
    match &copied.picture {
        Some((png, _)) if copied.item.text().is_none() => {
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.clone());
            ClipboardItem::new_image(&image)
        }
        _ => copied.item.clone(),
    }
}

/// `item` with the mark it was copied with here, when it is the last text
/// that was. Other programs do not keep marks.
fn with_mark(item: ClipboardItem) -> ClipboardItem {
    let same = |a: &ClipboardItem| {
        let plain = |i: &ClipboardItem| i.text().map(|t| t.replace("\r\n", "\n"));
        plain(a).is_some_and(|t| plain(&item) == Some(t))
    };
    let kept = KEPT.with_borrow(|k| k.as_ref().map(|k| k.item.clone()).filter(same));
    kept.unwrap_or(item)
}

/// The number of the last copy here, when `copied` is still that one.
pub fn ours(copied: &Copied) -> Option<u64> {
    let text = |i: &ClipboardItem| i.text().map(|t| t.replace("\r\n", "\n"));
    let png = |i: &ClipboardItem| {
        i.entries().iter().find_map(|e| match e {
            gpui::ClipboardEntry::Image(i) => Some(i.bytes.clone()),
            _ => None,
        })
    };
    let same = KEPT.with_borrow(|k| {
        k.as_ref().is_some_and(|k| {
            // Linux gives no HTML to anybody.
            let html = !cfg!(windows) || k.html == copied.html;
            let words = text(&k.item);
            if !html || words != text(&copied.item) {
                return false;
            }
            // With neither words nor HTML the picture has to be the same.
            // Windows may give a few bytes more than were put there.
            let only = words.is_none() && copied.html.is_none();
            let (was, is) = (png(&item_for_gpui(k)), png(&copied.item));
            !only || matches!((was, is), (Some(was), Some(is)) if is.starts_with(&was))
        })
    });
    same.then(|| COUNT.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str, html: Option<&str>) -> Copied {
        Copied {
            item: ClipboardItem::new_string(t.into()),
            html: html.map(|h| h.as_bytes().to_vec()),
            ..Copied::default()
        }
    }

    #[test]
    fn only_the_same_text_with_the_same_look_is_ours() {
        let item = ClipboardItem::new_string_with_metadata("a\r\nb".into(), "mark".into());
        KEPT.set(Some(Copied {
            item: item.clone(),
            ..text("", Some("<b>"))
        }));
        assert!(ours(&text("a\nb", Some("<b>"))).is_some());
        assert!(ours(&text("a\nc", Some("<b>"))).is_none());
        if cfg!(windows) {
            assert!(ours(&text("a\nb", Some("<i>"))).is_none());
            assert!(ours(&text("a\nb", None)).is_none());
        }
        let back = with_mark(ClipboardItem::new_string("a\nb".into()));
        assert_eq!(back.metadata(), item.metadata());
        let other = with_mark(ClipboardItem::new_string("b".into()));
        assert_eq!(other.metadata(), None);
    }

    #[test]
    fn a_picture_is_ours_when_its_bytes_are() {
        let picture = |bytes: &[u8]| Copied {
            picture: Some((bytes.to_vec(), Vec::new())),
            ..Copied::default()
        };
        let there = |bytes: &[u8]| Copied {
            item: item_for_gpui(&picture(bytes)),
            ..Copied::default()
        };
        KEPT.set(Some(picture(b"abc")));
        assert!(ours(&there(b"abc")).is_some());
        assert!(ours(&there(b"abc\0")).is_some());
        assert!(ours(&there(b"abd")).is_none());
        assert!(ours(&Copied::default()).is_none());
    }

    #[test]
    fn a_folder_can_be_the_clipboard() {
        let name = format!("nexis-clipboard-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let mut copied = text("a\u{905}", Some("<b>"));
        copied.sheet = Some("<x/>".into());
        folder::write(&folder, &copied);
        assert_eq!(folder::read(&folder), Some(copied));
        // What was there before is gone.
        folder::write(&folder, &text("b", None));
        assert_eq!(folder::read(&folder), Some(text("b", None)));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
