//! Files as the clipboard: `text.txt`, `html.bin`, `sheet.xml`,
//! `picture.png` and `picture.dib`, as other programs would get them.

use std::fs;
use std::path::Path;

use gpui::{ClipboardEntry, ClipboardItem, Image, ImageFormat};

use super::Copied;

const TEXT: &str = "text.txt";
const HTML: &str = "html.bin";
const SHEET: &str = "sheet.xml";
const PNG: &str = "picture.png";
const BITMAP: &str = "picture.dib";

pub fn read(folder: &Path) -> Option<Copied> {
    let bytes = |name: &str| fs::read(folder.join(name)).ok();
    let words = |name: &str| fs::read_to_string(folder.join(name)).ok();
    let mut item = Copied::default().item;
    if let Some(text) = words(TEXT) {
        item = ClipboardItem::new_string(text);
    }
    let picture = bytes(PNG).map(|b| (ImageFormat::Png, b));
    let picture = picture.or_else(|| Some((ImageFormat::Bmp, bytes("picture.bmp")?)));
    if let Some((format, bytes)) = picture {
        let image = Image::from_bytes(format, bytes);
        item.entries.push(ClipboardEntry::Image(image));
    }
    let copied = Copied {
        item,
        html: bytes(HTML),
        sheet: words(SHEET),
        picture: None,
    };
    let any = !copied.item.entries().is_empty() || copied.html.is_some();
    any.then_some(copied)
}

pub fn write(folder: &Path, copied: &Copied) {
    let _ = fs::create_dir_all(folder);
    let put = |name: &str, bytes: Option<&[u8]>| {
        let file = folder.join(name);
        let _ = match bytes {
            Some(b) => fs::write(file, b),
            None => fs::remove_file(file),
        };
    };
    let text = copied.item.text();
    put(TEXT, text.as_ref().map(|t| t.as_bytes()));
    put(HTML, copied.html.as_deref());
    put(SHEET, copied.sheet.as_ref().map(|s| s.as_bytes()));
    let picture = copied.picture.as_ref();
    put(PNG, picture.map(|p| &p.0[..]));
    put(BITMAP, picture.map(|p| &p.1[..]));
}
