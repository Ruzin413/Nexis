//! What GPUI does not know of the clipboard of Windows: HTML and Excel's
//! cells, and many forms of one thing in one go.

use clipboard_win::{Clipboard, options::NoClear, raw};

use super::Copied;

/// Another program may have it open just now.
const TRIES: usize = 10;
/// Larger than that nothing is read.
const MOST: usize = 128 << 20;
const HTML: &str = "HTML Format";
const SHEET: &str = "XML Spreadsheet";
const PNG: &str = "PNG";
/// `CF_DIB`.
const BITMAP: u32 = 8;

fn format(name: &str) -> Option<u32> {
    raw::register_format(name).map(|f| f.get())
}

fn bytes(name: &str) -> Option<Vec<u8>> {
    let format = format(name).filter(|f| raw::is_format_avail(*f))?;
    raw::size(format).filter(|s| s.get() <= MOST)?;
    let mut out = Vec::new();
    raw::get_vec(format, &mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

/// The HTML and the cells of Excel.
pub fn read() -> (Option<Vec<u8>>, Option<String>) {
    let Ok(_open) = Clipboard::new_attempts(TRIES) else {
        return (None, None);
    };
    let sheet = bytes(SHEET).map(|b| {
        let end = b.iter().position(|b| *b == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    });
    let html = bytes(HTML).map(|mut b| {
        // Windows may give more than was put there.
        b.truncate(b.iter().position(|b| *b == 0).unwrap_or(b.len()));
        b
    });
    (html, sheet)
}

/// Puts everything there. False when it could not.
pub fn write(copied: &Copied) -> bool {
    let Ok(_open) = Clipboard::new_attempts(TRIES) else {
        return false;
    };
    if raw::empty().is_err() {
        return false;
    }
    let mut done = false;
    let mut put = |format: Option<u32>, bytes: &[u8]| {
        done |= format.is_some_and(|f| raw::set_without_clear(f, bytes).is_ok());
    };
    // The best first: programs take the first that they know.
    if let Some(html) = &copied.html {
        // Programs read up to a zero.
        put(format(HTML), &[&html[..], &[0]].concat());
    }
    if let Some((png, bitmap)) = &copied.picture {
        put(format(PNG), png);
        put(Some(BITMAP), bitmap);
    }
    if let Some(text) = copied.item.text() {
        // As GPUI does it: no zeros, and the line ends of Windows.
        let text = text.replace('\0', " ").replace("\r\n", "\n");
        done |= raw::set_string_with(&text.replace('\n', "\r\n"), NoClear).is_ok();
    }
    done
}
