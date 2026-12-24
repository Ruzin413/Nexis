//! Between the clipboard and the documents: text, cells and pictures of other
//! programs, and what they get from here.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use ed_html::{Content, Kind};
use ed_model::doc::Inline;
use ed_model::sheet::Workbook;
use ed_ui::clipboard::{self, Copied};
use gpui::{App, ClipboardEntry, ClipboardItem};

use crate::canvas::{Canvas, Picture};
use crate::view::write_png;

/// Of the HTML that others get; what is longer goes out as text only.
const MOST_HTML: usize = 64 << 20;
const MOST_PICTURE: u64 = 64 << 20;
/// Of a copy in another window.
const MOST_PART: u64 = 512 << 20;
/// Of a picture that others get as a bitmap too.
const MOST_DOTS: u64 = 25_000_000;
/// What earlier copies left behind goes after a day.
const KEPT: Duration = Duration::from_secs(24 * 3600);

/// What the HTML there says, with the pictures it may bring.
pub(crate) fn content(copied: &Copied) -> Option<Content> {
    let page = ed_html::unwrap(copied.html.as_ref()?)?;
    let content = ed_html::read(&page, &mut picture_of);
    (!content.is_empty()).then_some(content)
}

/// A picture, or files, and no words: as copied in a browser, where the HTML
/// has only the address of the picture.
pub(crate) fn is_picture(copied: &Copied) -> bool {
    let mut any = false;
    for e in copied.item.entries() {
        match e {
            ClipboardEntry::String(t) if !t.text().trim().is_empty() => return false,
            ClipboardEntry::String(_) => {}
            ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_) => any = true,
        }
    }
    any
}

/// The bytes behind the address of a picture. Only files are read that Office
/// and Nexis themselves put into the folder for temporary files: nothing from
/// the net and nothing else of this PC.
fn picture_of(address: &str) -> Option<Vec<u8>> {
    let path = file_of(address)?;
    let temp = std::fs::canonicalize(std::env::temp_dir()).ok()?;
    let path = std::fs::canonicalize(path).ok()?;
    let inside = path.strip_prefix(&temp).ok()?;
    let first = inside
        .components()
        .next()?
        .as_os_str()
        .to_str()?
        .to_lowercase();
    if !first.starts_with("msohtmlclip") && first != FOLDER {
        return None;
    }
    let about = std::fs::metadata(&path).ok()?;
    if !about.is_file() || about.len() > MOST_PICTURE {
        return None;
    }
    std::fs::read(path).ok()
}

/// `file:///C:/a%20b.png` as a path. Never one of another computer.
fn file_of(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file:///")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let mut all = rest.bytes();
    while let Some(b) = all.next() {
        if b != b'%' {
            bytes.push(b);
            continue;
        }
        let digit = |b: Option<u8>| char::from(b?).to_digit(16);
        let (high, low) = (digit(all.next())?, digit(all.next())?);
        bytes.push((high * 16 + low) as u8);
    }
    let path = String::from_utf8(bytes).ok()?.replace('\\', "/");
    let letter = path.starts_with(|c: char| c.is_ascii_alphabetic());
    let disk = letter && path[1..].starts_with(":/") && !path.contains("//");
    let wrong = path[..].chars().any(char::is_control) || path.get(2..)?.contains(':');
    (disk && !wrong).then(|| PathBuf::from(path))
}

fn address_of(path: &Path) -> String {
    let mut out = String::from("file:///");
    for b in path.to_string_lossy().replace('\\', "/").bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => out.push(b.into()),
            b'/' | b':' | b'.' | b'-' | b'_' | b'~' => out.push(b.into()),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

const FOLDER: &str = "nexis-copied";

/// A new, empty folder for the pictures of one copy.
fn folder() -> Option<PathBuf> {
    let all = std::env::temp_dir().join(FOLDER);
    for old in std::fs::read_dir(&all).into_iter().flatten().flatten() {
        let age = old.metadata().and_then(|m| m.modified());
        let age = age
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|a| a > KEPT) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let own = all.join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&own);
    std::fs::create_dir_all(&own).ok()?;
    Some(own)
}

/// What other windows of Nexis find a copy by.
pub(crate) fn mark() -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_millis());
    format!("{}-{now}-{count}", std::process::id())
}

/// The file with all of a copy, for other windows.
fn file_of_mark(mark: &str, ending: &str) -> Option<PathBuf> {
    let known = |c: char| c.is_ascii_digit() || c == '-';
    if mark.len() > 60 || !mark.chars().all(known) {
        return None;
    }
    let process = mark.split('-').next().filter(|p| !p.is_empty())?;
    let folder = std::env::temp_dir().join(FOLDER).join(process);
    Some(folder.join(format!("{mark}.{ending}")))
}

/// Writes all of a copy for other windows of Nexis, in its own time.
pub(crate) fn leave(
    mark: &str,
    ending: &str,
    write: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
    cx: &App,
) {
    if clipboard::is_private() {
        return;
    }
    let Some(file) = file_of_mark(mark, ending) else {
        return;
    };
    let done = async move {
        let Some(folder) = file.parent() else { return };
        let _ = std::fs::create_dir_all(folder);
        // Those of earlier copies are not asked for any more.
        for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let old = old.path();
            let kind = old.extension().and_then(|e| e.to_str());
            if matches!(kind, Some("docx" | "xlsx" | "pptx" | "part")) {
                let _ = std::fs::remove_file(old);
            }
        }
        let Some(bytes) = write() else { return };
        // It has its name when all of it is there.
        let begun = file.with_extension("part");
        if std::fs::write(&begun, bytes).is_ok() {
            let _ = std::fs::rename(&begun, &file);
        }
    };
    cx.background_executor().spawn(done).detach();
}

const MARK: &str = "<meta name=Nexis content=\"";
const PNG_MARK: &[u8] = b"tEXtNexis\0";

/// The mark another window put into this copy.
fn mark_of(there: &Copied) -> Option<String> {
    let digits = |bytes: &[u8]| -> String {
        let known = |b: &&u8| b.is_ascii_digit() || **b == b'-';
        let mark = bytes.iter().take(60).take_while(known);
        mark.map(|b| char::from(*b)).collect()
    };
    let after = |all: &[u8], start: &[u8]| {
        // It is in the head of the page or of the picture.
        let all = &all[..all.len().min(8192)];
        let at = all.windows(start.len()).position(|w| w == start)?;
        Some((at, digits(&all[at + start.len()..])))
    };
    // In a picture the check sum comes right after it, which may begin with
    // a digit; how long the piece is stands before it.
    let in_picture = |all: &[u8]| {
        let (at, mark) = after(all, PNG_MARK)?;
        let long = all.get(at.checked_sub(4)?..at)?.try_into().ok()?;
        let long = u32::from_be_bytes(long) as usize;
        let long = long.checked_sub(PNG_MARK.len() - 4)?;
        Some(mark.get(..long)?.to_owned())
    };
    let html = there.html.as_deref();
    html.and_then(|h| Some(after(h, MARK.as_bytes())?.1))
        .or_else(|| {
            there.item.entries().iter().find_map(|e| match e {
                ClipboardEntry::Image(i) => in_picture(&i.bytes),
                _ => None,
            })
        })
}

/// What another window left for this copy.
pub(crate) fn left(there: &Copied, ending: &str) -> Option<Vec<u8>> {
    let file = file_of_mark(&mark_of(there)?, ending)?;
    let size = std::fs::metadata(&file).ok()?.len();
    if size > MOST_PART {
        return None;
    }
    std::fs::read(file).ok()
}

/// A page for `HTML Format` with a mark in its head.
pub(crate) fn marked(page: &str, mark: &str) -> String {
    page.replacen("<head>\n", &format!("<head>\n{MARK}{mark}\">\n"), 1)
}

/// The page for `HTML Format`, its pictures in files.
pub(crate) fn html(content: &Content, kind: Kind, mark: Option<&str>) -> Option<Vec<u8>> {
    let folder = match cfg!(windows) && !content.media.is_empty() {
        true => folder(),
        false => None,
    };
    let mut names: Vec<(String, String)> = Vec::new();
    let page = ed_html::write(content, kind, &mut |name, media| {
        if let Some((_, address)) = names.iter().find(|n| n.0 == name) {
            return Some(address.clone());
        }
        let (_, ending) = ed_editor::picture::picture_type(&media.bytes)?;
        let file = folder
            .as_ref()?
            .join(format!("image{:03}.{ending}", names.len() + 1));
        std::fs::write(&file, &media.bytes).ok()?;
        let address = address_of(&file);
        names.push((name.to_string(), address.clone()));
        Some(address)
    });
    let page = match mark {
        Some(mark) => marked(&page, mark),
        None => page,
    };
    (page.len() <= MOST_HTML).then(|| ed_html::wrap(&page))
}

/// Puts what is copied there, in all its forms. The number tells it apart
/// from what is copied later. `picture` comes with its pixels for each one at
/// 96 to an inch.
pub(crate) fn put(
    text: Option<String>,
    html: Option<Vec<u8>>,
    picture: Option<(Picture, f32)>,
    mark: Option<&str>,
    cx: &App,
) -> u64 {
    let mut copied = Copied {
        html,
        picture: picture.map(|(p, scale)| {
            let png = png(&p, scale);
            let png = match mark {
                Some(mark) => crate::view::with_text(png, &format!("Nexis\0{mark}")),
                None => png,
            };
            (png, bitmap(&p, scale))
        }),
        ..Copied::default()
    };
    if let Some(text) = text {
        copied.item = ClipboardItem::new_string(text);
    }
    clipboard::write_all(cx, copied)
}

/// The picture that is all of `content`, for programs that take only one.
pub(crate) fn lone_picture(content: &Content) -> Option<Picture> {
    let [ed_html::Block::Para(p)] = &content.blocks[..] else {
        return None;
    };
    let ([Inline::Image(image)], 1) = (&p.text.text.objects[..], p.text.text.text.chars().count())
    else {
        return None;
    };
    let media = content.media.get(&image.media)?;
    let (w, h) = ed_editor::picture::picture_size(&media.bytes)?;
    if u64::from(w) * u64::from(h) > MOST_DOTS {
        return None;
    }
    let format = crate::paint::image_format(&media.content_type)?;
    let svg = gpui::SvgRenderer::new(std::sync::Arc::new(()));
    let image = gpui::Image::from_bytes(format, media.bytes.to_vec());
    let image = image.to_image_data(svg).ok()?;
    Picture::from_image(&image)
}

thread_local! {
    /// The cells copied last, with the number of the copy.
    static CELLS: RefCell<Option<(u64, Arc<Workbook>)>> = const { RefCell::new(None) };
}

/// Puts cells there, and all of them in a file for other windows.
pub(crate) fn put_cells(
    cx: &App,
    item: ClipboardItem,
    html: Option<Vec<u8>>,
    part: Option<Workbook>,
) -> u64 {
    let mark = mark();
    let page = html.as_deref().and_then(ed_html::unwrap);
    let copied = Copied {
        item,
        html: page.map(|p| ed_html::wrap(&marked(&p, &mark))),
        ..Copied::default()
    };
    let number = clipboard::write_all(cx, copied);
    let part = part.map(Arc::new);
    if let Some(part) = part.clone().filter(|_| html.is_some()) {
        leave(&mark, "xlsx", move || ed_xlsx::save_new(&part).ok(), cx);
    }
    CELLS.set(part.map(|p| (number, p)));
    number
}

/// Cells of another workbook with all that belongs to them.
pub(crate) fn cells(there: &Copied, ours: Option<u64>) -> Option<Arc<Workbook>> {
    if ours.is_some() {
        return CELLS.with_borrow(|c| {
            let own = c.as_ref().filter(|c| Some(c.0) == ours);
            own.map(|c| c.1.clone())
        });
    }
    let bytes = left(there, "xlsx")?;
    ed_xlsx::open(&bytes).ok().map(|w| Arc::new(w.0))
}

/// Pixels to a metre.
fn density(scale: f32) -> u32 {
    (scale * 96.0 / 0.0254).round() as u32
}

fn png(p: &Picture, scale: f32) -> Vec<u8> {
    let png = write_png(p.width, p.height, p.pixels.as_flattened(), 4, 3);
    crate::view::with_density(png, density(scale))
}

/// The picture on white, as programs show it that know no clear pixels: rows
/// from the bottom up, of 24 bits, filled to 4 bytes.
fn bitmap(p: &Picture, scale: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(40 + p.height * (p.width * 3 + 3));
    for v in [40u32, p.width as u32, p.height as u32] {
        out.extend(v.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    // Nothing packed, the size of it, the dots to a metre, no list of colors.
    for v in [0, 0, density(scale), density(scale), 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in p.pixels.chunks_exact(p.width.max(1)).rev() {
        let start = out.len();
        for &[r, g, b, a] in row {
            let on = |c: u8| {
                let a = u32::from(a);
                ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8
            };
            out.extend([on(b), on(g), on(r)]);
        }
        while (out.len() - start) % 4 != 0 {
            out.push(0);
        }
    }
    out
}

/// What was drawn, without the clear edges around it.
pub(crate) fn drawn(canvas: &Canvas) -> Option<Picture> {
    let (width, height) = (canvas.area.width, canvas.area.height);
    let pixels = canvas.straight();
    let picture = Picture::from_rgba(width as u32, height as u32, pixels.as_flattened())?;
    let seen = |x: usize, y: usize| picture.pixels[y * width + x][3] > 0;
    let row = |y: &usize| (0..width).any(|x| seen(x, *y));
    let top = (0..height).find(row)?;
    let bottom = (0..height).rev().find(row)?;
    let column = |x: &usize| (top..=bottom).any(|y| seen(*x, y));
    let left = (0..width).find(column)?;
    let right = (0..width).rev().find(column)?;
    let mut out = Vec::new();
    for y in top..=bottom {
        let row = &picture.pixels[y * width..(y + 1) * width];
        out.extend_from_slice(row[left..=right].as_flattened());
    }
    Picture::from_rgba((right - left + 1) as u32, (bottom - top + 1) as u32, &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_this_pc_have_a_path() {
        let path = |a: &str| file_of(a).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            path("file:///C:/a%20b/%E0%A4%85.png").as_deref(),
            Some("C:/a b/अ.png")
        );
        for wrong in [
            "file://server/share/a.png",
            "file://///server/share/a.png",
            "file:////server/a.png",
            "file:///C:/a//server",
            "file:///C:/a.png:stream",
            "file:///%5C%5Cserver/a.png",
            "file:///C:/a%2",
            "file:///अ:/a",
            "https://a.example/b.png",
            "C:/a.png",
            "",
        ] {
            assert_eq!(path(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn pictures_are_read_from_one_place_only() {
        let _alone = FOLDER_TESTS.lock();
        let name = format!("nexis-other-{}.png", std::process::id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(picture_of(&address_of(&file)), None);
        std::fs::remove_file(&file).unwrap();
        if cfg!(windows) {
            let own = folder().unwrap().join("a b.png");
            std::fs::write(&own, b"x").unwrap();
            assert_eq!(picture_of(&address_of(&own)), Some(b"x".to_vec()));
            let up = own.parent().unwrap().join("../../x.png");
            assert_eq!(picture_of(&address_of(&up)), None);
        }
    }

    #[test]
    fn a_bitmap_is_on_white_and_upside_down() {
        let p = Picture::from_rgba(1, 2, &[255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        let b = bitmap(&p, 1.0);
        assert_eq!(b.len(), 40 + 8);
        assert_eq!(b[40..], [255, 255, 255, 0, 0, 0, 255, 0]);
        // A file with its head is one that the decoder knows.
        let mut file = b"BM".to_vec();
        file.extend((14 + b.len() as u32).to_le_bytes());
        file.extend([0; 4]);
        file.extend(54u32.to_le_bytes());
        file.extend(&b);
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Bmp, file);
        let svg = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        let back = Picture::from_image(&image.to_image_data(svg).unwrap()).unwrap();
        assert_eq!(back.pixels[..], [[255, 0, 0, 255], [255, 255, 255, 255]]);
    }

    #[test]
    fn a_png_keeps_clear_pixels() {
        let p = Picture::from_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png(&p, 2.0));
        let svg = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        let back = Picture::from_image(&image.to_image_data(svg).unwrap()).unwrap();
        assert_eq!(back.pixels, p.pixels);
        // Two pixels for one: it is shown half as large.
        let size = ed_editor::picture::natural_size(&png(&p, 2.0));
        assert_eq!(size, Some((1, 1)));
        let size = ed_editor::picture::natural_size(&png(&p, 1.0));
        assert_eq!(size, Some((2, 1)));
    }

    /// Tests that use the folder of this process, which each copy clears.
    static FOLDER_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_mark_leads_to_the_file_of_the_copy() {
        let _alone = FOLDER_TESTS.lock();
        let mark = mark();
        let file = file_of_mark(&mark, "docx").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"all").unwrap();
        let page = "<html>\n<head>\n</head>";
        let html = ed_html::wrap(&marked(page, &mark));
        let there = Copied {
            html: Some(html),
            ..Copied::default()
        };
        assert_eq!(left(&there, "docx").as_deref(), Some(&b"all"[..]));
        assert_eq!(left(&there, "xlsx"), None);
        // A picture can have it too.
        let p = Picture::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
        let png = crate::view::with_text(png(&p, 1.0), &format!("Nexis\0{mark}"));
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
        let there = Copied {
            item: ClipboardItem::new_image(&image),
            ..Copied::default()
        };
        assert_eq!(left(&there, "docx").as_deref(), Some(&b"all"[..]));
        // Whatever the check sum after the mark begins with.
        for n in 0..300 {
            let mark = format!("{mark}{n}");
            let png = crate::view::with_text(super::png(&p, 1.0), &format!("Nexis\0{mark}"));
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
            let there = Copied {
                item: ClipboardItem::new_image(&image),
                ..Copied::default()
            };
            assert_eq!(mark_of(&there).as_deref(), Some(&*mark));
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(left(&there, "docx"), None);
        for wrong in ["../../x", "", "-", "C:/a", "1/2"] {
            assert_eq!(file_of_mark(wrong, "docx"), None, "{wrong}");
        }
    }
}
