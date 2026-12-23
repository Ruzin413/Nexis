//! Makes a PDF of a Word document, a presentation or sheets. Everything is laid out
//! anew by the code that draws the screen, so what is open stays untouched
//! and this can run away from the window's thread.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use ed_editor::rich::DocEditor;
use ed_grid::{Book, PageAbout};
use ed_model::doc::{Doc, Media, OBJECT};
use ed_model::sheet::Workbook;
use ed_model::slides::Presentation;
use ed_pdf::{PdfExport, Picture, TextSpan};
use ed_render::{DisplayList, FontId, Glyph, Item, PathCmd, Point, Rect, Scale};
use ed_slides::Renderer;
use ed_text::{FontMatch, FontStore, ShapedText, Shaper, StyledRun, TextShaper};

use crate::paint::image_format;

/// A pixel is 1/96 inch, a PDF point 1/72.
const POINTS: f32 = 0.75;

/// The file at `from` as a PDF at `to`, for `--export`.
pub fn convert(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    use crate::files::{sheet_file, slides_file, word_file};
    let bytes = std::fs::read(from).map_err(|e| e.to_string())?;
    let name = |part: Option<&std::ffi::OsStr>| -> String {
        part.unwrap_or_default().to_string_lossy().into_owned()
    };
    let title = name(from.file_stem());
    let kind = name(from.extension()).to_ascii_lowercase();
    if kind == "pdf" {
        let made = crate::pdf_word::file(bytes)?;
        return std::fs::write(to, made).map_err(|e| e.to_string());
    }
    let pdf = match kind.as_str() {
        "docx" => word(word_file::read_docx(&bytes)?.0, &title)?,
        "pptx" => slides(&slides_file::read_pptx(&bytes)?.0, &title)?,
        "xlsx" => {
            let book = sheet_file::read_xlsx(&bytes)?.0.workbook().clone();
            let all: Vec<usize> = (0..book.sheets.len()).collect();
            let about = (name(from.file_name()), String::new());
            sheets(book, &all, &title, about)?
        }
        _ => return Err(format!("{} cannot become a PDF.", from.display())),
    };
    std::fs::write(to, pdf).map_err(|e| e.to_string())
}

/// The document as a PDF, each page at its own size.
pub fn word(doc: Doc, title: &str) -> Result<Vec<u8>, String> {
    let texts = RefCell::default();
    let mut out = Pages::new(title)?;
    let media = doc.media.clone();
    let mut editor = DocEditor::new(Recorder::new(&texts)?, doc);
    editor.set_cursor_visible(false);
    editor.lay_out_all();
    for page in editor.page_list() {
        let paper = Rect::new(0.0, 0.0, page.width, page.height);
        let mut items = editor.print_page(&page).items;
        // On paper the printer leaves it out, as Word does; in a file it is
        // part of what the page looks like.
        if let Some(rgb) = editor.page_color() {
            let color = ed_render::Color(rgb << 8 | 0xFF);
            items.insert(0, Item::Rect { rect: paper, color });
        }
        out.add(paper, items, &media, &texts.borrow())?;
    }
    out.finish()
}

/// The presentation as a PDF, one page per slide that is not hidden.
pub fn slides(pres: &Presentation, title: &str) -> Result<Vec<u8>, String> {
    let texts = RefCell::default();
    let mut out = Pages::new(title)?;
    let mut renderer = Renderer::new(Recorder::new(&texts)?);
    for &id in pres.slide_ids() {
        if pres.slide(id).is_none_or(|s| s.hidden) {
            continue;
        }
        let Some(scene) = renderer.scene(pres, id) else {
            continue;
        };
        let page = Rect::new(0.0, 0.0, scene.width, scene.height);
        out.add(page, scene.items.clone(), &pres.media, &texts.borrow())?;
    }
    if out.count == 0 {
        return Err("Every slide is hidden, so there is nothing to put in a PDF.".into());
    }
    out.finish()
}

/// The sheets with these numbers as a PDF, on the pages their page setup
/// gives, numbered through. `file` and `folder` are for headers that name
/// them.
pub fn sheets(
    workbook: Workbook,
    which: &[usize],
    title: &str,
    (file, folder): (String, String),
) -> Result<Vec<u8>, String> {
    let texts = RefCell::default();
    let shaper = Recorder::new(&texts)?;
    let mut out = Pages::new(title)?;
    let book = Book::as_it_is(workbook);
    let divided: Vec<_> = which.iter().map(|&s| (s, book.pages(s, &shaper))).collect();
    let mut about = PageAbout {
        file,
        folder,
        first: Some(1),
        total: Some(divided.iter().map(|(_, p)| p.count()).sum()),
    };
    for (sheet, pages) in &divided {
        for index in 0..pages.count() {
            let Some(page) = book.draw_page(*sheet, pages, index, &about, &shaper) else {
                continue;
            };
            let media = page.media.into_iter().filter_map(|(key, bytes)| {
                let content_type = content_type(&bytes)?.to_owned();
                Some((
                    key,
                    Media {
                        content_type,
                        bytes,
                    },
                ))
            });
            let paper = Rect::new(0.0, 0.0, page.width, page.height);
            out.add(paper, page.list.items, &media.collect(), &texts.borrow())?;
        }
        about.first = about.first.map(|n| n + pages.count() as i64);
    }
    if out.count == 0 {
        return Err("There is nothing on the sheet, so there is nothing to put in a PDF.".into());
    }
    out.finish()
}

/// The kind of a picture, by how its file starts.
pub(crate) fn content_type(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => "image/tiff",
        _ => return None,
    })
}

/// The PDF being put together.
struct Pages {
    export: PdfExport,
    /// Media looked at already, whether or not it could be shown.
    pictures: BTreeSet<String>,
    /// Fonts used so far, and whether they are in the file. Letters of the
    /// others are drawn as shapes.
    fonts: BTreeMap<FontId, bool>,
    count: usize,
}

impl Pages {
    fn new(title: &str) -> Result<Pages, String> {
        let mut export = PdfExport::new();
        export.set_title(title);
        Ok(Pages {
            export,
            pictures: BTreeSet::new(),
            fonts: BTreeMap::new(),
            count: 0,
        })
    }

    fn add(
        &mut self,
        page: Rect,
        items: Vec<Item>,
        media: &BTreeMap<String, Media>,
        texts: &Texts,
    ) -> Result<(), String> {
        let mut spans = Vec::new();
        let items = self.add_fonts(items);
        let items = plain(items, texts, &mut 0, &mut spans);
        self.add_pictures(&items, media);
        let to_page = Scale {
            s: 1.0,
            dx: -page.x,
            dy: -page.y,
        };
        let list = DisplayList {
            items: to_page.items(&items),
        };
        self.export
            .add_page(page.w * POINTS, page.h * POINTS, POINTS, &list, &spans)
            .map_err(|e| e.to_string())?;
        self.count += 1;
        Ok(())
    }

    /// Puts the fonts of `items` in the file. Letters of fonts that may not be
    /// in a PDF or cannot become shapes.
    fn add_fonts(&mut self, items: Vec<Item>) -> Vec<Item> {
        let mut out = Vec::with_capacity(items.len());
        for mut item in items {
            match &mut item {
                Item::Rotated { items, .. } => *items = self.add_fonts(std::mem::take(items)),
                Item::Layer(layer) => {
                    layer.items = self.add_fonts(std::mem::take(&mut layer.items));
                }
                Item::Glyphs {
                    origin,
                    size,
                    color,
                    glyphs,
                } => {
                    let mut shapes = Vec::new();
                    glyphs.retain(|g| {
                        let is_in = *self
                            .fonts
                            .entry(g.font)
                            .or_insert_with(|| add_font(&mut self.export, g.font).is_some());
                        if !is_in {
                            shapes.extend(shape(g, *origin, *size));
                        }
                        is_in
                    });
                    if !shapes.is_empty() {
                        out.push(Item::Path {
                            cmds: shapes,
                            color: *color,
                            stroke: None,
                        });
                    }
                    if glyphs.is_empty() {
                        continue;
                    }
                }
                _ => {}
            }
            out.push(item);
        }
        out
    }

    fn add_pictures(&mut self, items: &[Item], media: &BTreeMap<String, Media>) {
        for item in items {
            match item {
                Item::Image { media: key, .. }
                | Item::ClippedImage { media: key, .. }
                | Item::Picture { media: key, .. } => {
                    if self.pictures.insert(key.clone())
                        && let Some(picture) = media.get(key).and_then(picture)
                    {
                        self.export.add_picture(key.clone(), picture);
                    }
                }
                Item::Rotated { items, .. } => self.add_pictures(items, media),
                Item::Layer(layer) => self.add_pictures(&layer.items, media),
                _ => {}
            }
        }
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        self.export.finish().map_err(|e| e.to_string())
    }
}

fn add_font(export: &mut PdfExport, font: FontId) -> Option<()> {
    let store = FontStore::shared().ok()?;
    let origin = store.origin(font)?;
    let data = origin.bytes.as_ref();
    // The PDF takes one font, not a collection.
    let alone = match data.starts_with(b"ttcf") {
        true => Some(store.renamed(font, &origin.family)?),
        false => None,
    };
    let data = alone.as_deref().unwrap_or(data);
    export.add_slanted_font(font, data, origin.slant).ok()?;
    export.thicken_font(font, origin.thicker).ok()
}

/// The outline of a glyph where it stands on the page.
fn shape(glyph: &Glyph, origin: Point, size: f32) -> Vec<PathCmd> {
    let Ok(store) = FontStore::shared() else {
        return Vec::new();
    };
    let (x, y) = (origin.x + glyph.x, origin.y + glyph.y);
    let outline = store.outline(glyph.font, glyph.id & GLYPH, size);
    let place = |c: PathCmd| c.map(|p| Point::new(p.x + x, p.y + y));
    outline.into_iter().map(place).collect()
}

/// A JPEG as it is, anything else decoded as for the screen.
fn picture(media: &Media) -> Option<Picture> {
    let format = image_format(&media.content_type)?;
    if let Some(jpeg) = Picture::jpeg(&media.bytes) {
        return Some(jpeg);
    }
    let image = gpui::Image::from_bytes(format, media.bytes.to_vec())
        .to_image_data(gpui::SvgRenderer::new(Arc::new(())))
        .ok()?;
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    // GPUI keeps blue first.
    let (all, _) = pixels.as_chunks_mut::<4>();
    all.iter_mut().for_each(|p| p.swap(0, 2));
    Picture::rgba(
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
        &pixels,
    )
}

// ---- The text behind the glyphs ----

/// Set on the first glyph of a cluster by [`Recorder`].
const FIRST: u32 = 1 << 31;
const GLYPH: u32 = 0xFFFF;
const MOST_TEXTS: usize = 0x7FFF;

/// The different cluster texts seen, by the number in a glyph's bits 16 to
/// 30, counted from 1. 0 is a glyph whose text was not kept.
#[derive(Default)]
struct Texts {
    texts: Vec<String>,
    numbers: HashMap<String, u32>,
}

impl Texts {
    fn number(&mut self, text: &str) -> u32 {
        if let Some(&n) = self.numbers.get(text) {
            return n;
        }
        if self.texts.len() >= MOST_TEXTS {
            return 0;
        }
        self.texts.push(text.to_owned());
        let n = self.texts.len() as u32;
        self.numbers.insert(text.to_owned(), n);
        n
    }

    fn text(&self, id: u32) -> Option<&str> {
        let n = (id & !FIRST) >> 16;
        self.texts.get((n as usize).checked_sub(1)?).map(|t| &**t)
    }
}

/// Shapes text and notes in the upper half of each glyph id, which TrueType
/// leaves free, which text the glyph stands for. A display list then says
/// what its glyphs mean; [`plain`] takes the notes off again.
struct Recorder<'a> {
    shaper: TextShaper,
    texts: &'a RefCell<Texts>,
}

impl<'a> Recorder<'a> {
    fn new(texts: &'a RefCell<Texts>) -> Result<Self, String> {
        let shaper = crate::fonts::shaper().map_err(|e| e.to_string())?;
        Ok(Recorder { shaper, texts })
    }

    fn noted(&self, text: &str, mut shaped: ShapedText) -> ShapedText {
        let mut texts = self.texts.borrow_mut();
        let mut clusters = shaped.clusters.iter().peekable();
        while let Some(c) = clusters.next() {
            // A ligature is the first cluster's; the others it covers have
            // no glyphs, and their text belongs to it too.
            let mut end = c.text.end;
            while let Some(rest) = clusters.next_if(|r| r.glyphs.is_empty()) {
                end = rest.text.end;
            }
            let n = texts.number(text.get(c.text.start..end).unwrap_or_default());
            let glyphs = shaped.glyphs.get_mut(c.glyphs.clone()).unwrap_or_default();
            for (i, g) in glyphs.iter_mut().enumerate() {
                g.id = (g.id & GLYPH) | (n << 16) | if i == 0 { FIRST } else { 0 };
            }
        }
        shaped
    }
}

impl Shaper for Recorder<'_> {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        self.noted(text, self.shaper.shape(text, size))
    }
    fn graphemes(&self, text: &str) -> Vec<usize> {
        self.shaper.graphemes(text)
    }
    fn line_breaks(&self, text: &str) -> Vec<usize> {
        self.shaper.line_breaks(text)
    }
    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        self.shaper.word_at(text, at)
    }
    fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.shaper.outline(font, glyph & GLYPH, size)
    }
    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        self.noted(text, self.shaper.shape_runs(text, runs))
    }
    fn match_font(&self, name: &str) -> FontMatch {
        self.shaper.match_font(name)
    }
    fn origin(&self, font: FontId) -> Option<ed_text::FontOrigin> {
        self.shaper.origin(font)
    }
    fn share_above(&self, font: FontId) -> Option<f32> {
        self.shaper.share_above(font)
    }
}

/// `items` with real glyph ids, and in `spans` the text of the glyphs, which
/// are counted from `at` on. Leaves out what has no size to draw.
fn plain(items: Vec<Item>, texts: &Texts, at: &mut usize, spans: &mut Vec<TextSpan>) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in labels_first(items) {
        match &mut item {
            Item::Rect { rect, .. }
            | Item::Image { rect, .. }
            | Item::ClippedImage { clip: rect, .. }
                if !(rect.w > 0.0 && rect.h > 0.0) =>
            {
                continue;
            }
            Item::Glyphs { size, .. } if size.is_nan() || *size <= 0.0 => continue,
            Item::Glyphs { glyphs, .. } => {
                let mut open: Option<TextSpan> = None;
                for g in glyphs.iter_mut() {
                    let text = texts.text(g.id);
                    if g.id & FIRST == 0
                        && let Some(span) = &mut open
                    {
                        span.glyphs.end += 1;
                    } else {
                        spans.extend(open.take());
                        // The rest of a cluster whose start is elsewhere
                        // adds no text of its own.
                        open = text.map(|t| {
                            let t = if g.id & FIRST == 0 { "" } else { t };
                            TextSpan::new(*at..*at + 1, readable(t))
                        });
                    }
                    g.id &= GLYPH;
                    *at += 1;
                }
                spans.extend(open);
            }
            Item::Rotated { items, .. } => {
                *items = plain(std::mem::take(items), texts, at, spans);
            }
            Item::Layer(layer) => {
                layer.items = plain(std::mem::take(&mut layer.items), texts, at, spans);
            }
            _ => {}
        }
        out.push(item);
    }
    out
}

/// Tabs and breaks as spaces, without other control characters and the
/// marks that stand for objects.
fn readable(text: &str) -> String {
    text.chars()
        .filter(|&c| c != OBJECT && (!c.is_control() || c.is_whitespace()))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Puts a list label, which is drawn after its line, before it: some readers
/// take text in the order it is drawn.
fn labels_first(items: Vec<Item>) -> Vec<Item> {
    let place = |item: &Item| match item {
        Item::Glyphs { origin, glyphs, .. } => Some((origin.y, origin.x + glyphs.first()?.x)),
        _ => None,
    };
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    for item in items {
        let mut to = out.len();
        if let Some((y, x)) = place(&item) {
            while to > 0
                && let Some((other_y, other_x)) = place(&out[to - 1])
                && other_y == y
                && other_x > x
            {
                to -= 1;
            }
        }
        out.insert(to, item);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use ed_model::history::Document;
    use ed_model::slide_ops::SlideOp;
    use ed_render::Color;

    use super::*;
    use crate::files::{slides_file::read_pptx, word_file::read_docx};

    fn data(path: &str) -> Vec<u8> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        fs::read(root.join(path)).unwrap()
    }

    fn count(pdf: &[u8], what: &[u8]) -> usize {
        pdf.windows(what.len()).filter(|w| *w == what).count()
    }

    const PAGE: &[u8] = b"/Type /Page ";

    /// Writes a file to look at when `NEXIS_PDF_SAMPLES` names a folder.
    fn sample(name: &str, pdf: &[u8]) {
        if let Some(dir) = std::env::var_os("NEXIS_PDF_SAMPLES") {
            fs::write(PathBuf::from(dir).join(name), pdf).unwrap();
        }
    }

    /// 2 by 1 pixels: red, then blue. A row holds blue first.
    fn bmp() -> Media {
        let mut bytes = b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x01\0\0\0".to_vec();
        bytes.extend_from_slice(b"\x01\0\x18\0\0\0\0\0\x08\0\0\0");
        bytes.extend_from_slice(&[0; 16]);
        bytes.extend_from_slice(&[0, 0, 255, 255, 0, 0, 0, 0]);
        Media {
            content_type: "image/bmp".into(),
            bytes: bytes.into(),
        }
    }

    /// The text of what is drawn, as the PDF gets it.
    fn spans(text: &str) -> Vec<(Range<usize>, String)> {
        let texts = RefCell::default();
        let shaped = Recorder::new(&texts).unwrap().shape(text, 16.0);
        let items = vec![Item::Glyphs {
            origin: ed_render::Point::new(0.0, 0.0),
            size: 16.0,
            color: Color(0xFF),
            glyphs: shaped.glyphs.clone(),
        }];
        let mut spans = Vec::new();
        let items = plain(items, &texts.borrow(), &mut 0, &mut spans);
        let real = TextShaper::bundled().unwrap().shape(text, 16.0).glyphs;
        assert!(matches!(&items[0], Item::Glyphs { glyphs, .. } if *glyphs == real));
        spans.into_iter().map(|s| (s.glyphs, s.text)).collect()
    }

    #[test]
    fn glyphs_keep_their_text_in_english_and_devanagari() {
        for text in [
            "Office files, page 2",
            "नमस्ते क्षेत्र हिन्दी किताब",
            "aa\u{0915}\u{0915}",
        ] {
            let spans = spans(text);
            let joined: String = spans.iter().map(|s| s.1.as_str()).collect();
            assert_eq!(joined, text);
            assert!(spans.windows(2).all(|w| w[0].0.end == w[1].0.start));
        }
        // The vowel sign is drawn before its consonant but read after it.
        let ki = spans("कि");
        assert_eq!(ki, vec![(0..2, "कि".to_string())]);
        // One glyph, three letters.
        assert!(spans("office").contains(&(1..2, "ffi".to_string())));
    }

    #[test]
    fn turned_items_keep_pictures_and_text() {
        let texts = RefCell::default();
        let shaper = Recorder::new(&texts).unwrap();
        let mut style = ed_text::RunStyle::new(24.0);
        style.italic = true;
        let text = "office नेपाली";
        let run = StyledRun {
            len: text.len(),
            style,
        };
        let media = BTreeMap::from([("dots".to_string(), bmp())]);
        let inside = vec![
            Item::Rect {
                rect: Rect::new(100.0, 100.0, 200.0, 60.0),
                color: Color(0x00AA_0080),
            },
            Item::Glyphs {
                origin: ed_render::Point::new(110.0, 140.0),
                size: 24.0,
                color: Color(0xFF),
                glyphs: shaper.shape_runs(text, &[run]).glyphs,
            },
            Item::ClippedImage {
                clip: Rect::new(110.0, 180.0, 60.0, 30.0),
                image: Rect::new(80.0, 180.0, 120.0, 60.0),
                media: "dots".into(),
            },
        ];
        let turned = |degrees| Item::Rotated {
            center: ed_render::Point::new(200.0, 130.0),
            degrees,
            flip_h: false,
            flip_v: false,
            items: inside.clone(),
        };
        let mut out = Pages::new("turned").unwrap();
        let page = Rect::new(0.0, 0.0, 400.0, 300.0);
        for degrees in [0.0, 30.0] {
            let items = vec![turned(degrees)];
            out.add(page, items, &media, &texts.borrow()).unwrap();
        }
        let pdf = out.finish().unwrap();
        sample("turned.pdf", &pdf);
        assert_eq!(count(&pdf, b"/Subtype /Image"), 1);
        assert_eq!(count(&pdf, b"/FontFile2"), 2);
    }

    #[test]
    fn labels_come_before_their_line() {
        let run = |x: f32, y: f32, id: u32| Item::Glyphs {
            origin: ed_render::Point::new(x, y),
            size: 10.0,
            color: Color(0xFF),
            glyphs: vec![ed_render::Glyph {
                font: FontId(0),
                id,
                x: 0.0,
                y: 0.0,
            }],
        };
        let sorted = labels_first(vec![
            run(5.0, 10.0, 1),
            run(20.0, 20.0, 2),
            run(40.0, 20.0, 3),
            run(10.0, 20.0, 4),
            run(20.0, 30.0, 5),
        ]);
        let ids: Vec<u32> = sorted
            .iter()
            .filter_map(|i| match i {
                Item::Glyphs { glyphs, .. } => Some(glyphs[0].id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [1, 4, 2, 3, 5]);
    }

    #[test]
    fn a_word_document_gets_a_pdf_page_per_page() {
        let (doc, _) = read_docx(&data("docx/tests/data/word.docx")).unwrap();
        let mut editor = DocEditor::new(TextShaper::bundled().unwrap(), doc.clone());
        editor.set_viewport(1e9);
        editor.scroll_by(0.0);
        let pdf = word(doc, "word").unwrap();
        sample("word.pdf", &pdf);
        assert!(pdf.starts_with(b"%PDF-1."));
        assert_eq!(count(&pdf, PAGE), editor.page_info().1);
    }

    /// Word makes two pages of it, with the real fonts. Those that stand in
    /// for them are in the file under their own names, and as fonts.
    #[test]
    fn a_pdf_has_the_twins_of_missing_fonts() {
        let (doc, _) = read_docx(&data("docx/tests/data/twins.docx")).unwrap();
        let pdf = word(doc, "twins").unwrap();
        sample("twins.pdf", &pdf);
        assert_eq!(count(&pdf, PAGE), 2);
        for name in [
            "LiberationSerif",
            "LiberationSerif-Bold",
            "LiberationSerif-Italic",
            "LiberationSerif-BoldItalic",
            "LiberationSans-Bold",
            "LiberationMono",
            "Gelasio-Regular",
            "Caladea-Bold",
            "NotoSansDevanagari-Regular",
        ] {
            // Twice: the font and its letters.
            let base = format!("+{name}\n");
            let found = String::from_utf8_lossy(&pdf).replace([' ', '/'], "\n");
            assert!(found.contains(&base), "{name}");
        }
        assert_eq!(count(&pdf, b"/FontFile2"), 13);
    }

    #[test]
    fn a_long_document_loses_no_page_and_no_line() {
        let line = "Line of text, नेपाली पाठ र अङ्कहरू.";
        let text: Vec<String> = (0..400).map(|i| format!("{i} {line}")).collect();
        let mut editor = DocEditor::new(TextShaper::bundled().unwrap(), Doc::new());
        editor.insert_text(&text.join("\n"), "Paste");
        let doc = editor.doc().clone();
        // A new one, at the top: only what is below the view is laid out.
        let mut editor = DocEditor::new(TextShaper::bundled().unwrap(), doc.clone());
        editor.set_viewport(1e9);
        editor.scroll_by(0.0);
        let pages = editor.page_info().1;
        assert!(pages > 5);
        let pdf = word(doc, "long").unwrap();
        sample("long.pdf", &pdf);
        assert_eq!(count(&pdf, PAGE), pages);
    }

    #[test]
    fn tables_notes_and_changes_are_on_the_pdf_pages() {
        use ed_model::doc::NoteKind;
        let mut editor = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
        editor.type_text("Before the table");
        assert!(editor.insert_table(60, 3));
        editor.type_text("अन्तिम cell");
        let note: Vec<String> = (0..90).map(|i| format!("Note line {i}")).collect();
        editor.add_note(NoteKind::Footnote).unwrap();
        editor.type_text(&note.join("\n"));
        editor.close_header();
        editor.set_tracking(true);
        editor.type_text("tracked");
        let doc = editor.doc().clone();
        let mut editor = DocEditor::new(TextShaper::bundled().unwrap(), doc.clone());
        editor.lay_out_all();
        let pages = editor.page_list().len();
        assert!(pages >= 3);
        let pdf = word(doc, "table").unwrap();
        sample("table.pdf", &pdf);
        assert_eq!(count(&pdf, PAGE), pages);
    }

    #[test]
    fn hidden_slides_are_left_out() {
        let (mut pres, _) = read_pptx(&data("pptx/tests/data/powerpoint.pptx")).unwrap();
        let shown = |p: &Presentation| {
            let ids = p.slide_ids();
            ids.iter()
                .filter(|id| !p.slide(**id).unwrap().hidden)
                .count()
        };
        let all = slides(&pres, "all").unwrap();
        sample("slides.pdf", &all);
        assert_eq!(count(&all, PAGE), shown(&pres));
        let ids: Vec<_> = pres.slide_ids().to_vec();
        for (k, &slide) in ids.iter().enumerate() {
            let hidden = k > 0;
            pres.apply(&SlideOp::SetHidden { slide, hidden }).unwrap();
        }
        assert_eq!(count(&slides(&pres, "one").unwrap(), PAGE), 1);
        let slide = ids[0];
        let hidden = true;
        pres.apply(&SlideOp::SetHidden { slide, hidden }).unwrap();
        assert!(slides(&pres, "none").is_err());
    }

    #[test]
    fn sheets_get_the_pages_of_their_page_setup() {
        let (wb, _) = ed_xlsx::open(&data("grid/tests/data/pages.xlsx")).unwrap();
        let names = || ("Pages.xlsx".to_owned(), "C:\\".to_owned());
        let book = Book::as_it_is(wb.clone());
        let shaper = TextShaper::bundled().unwrap();
        let count_of = |s| book.pages(s, &shaper).count();
        let one = sheets(wb.clone(), &[0], "one", names()).unwrap();
        sample("sheet.pdf", &one);
        assert_eq!(count(&one, PAGE), count_of(0));
        assert!(count_of(0) > 10);
        let all: Vec<usize> = (0..wb.sheets.len()).collect();
        let pdf = sheets(wb, &all, "all", names()).unwrap();
        sample("sheets.pdf", &pdf);
        assert_eq!(
            count(&pdf, PAGE),
            all.iter().map(|&s| count_of(s)).sum::<usize>()
        );
        assert!(sheets(Workbook::default(), &[0], "none", names()).is_err());
    }

    /// Makes PDFs of the workbooks in the folder `NEXIS_PDF_SAMPLES`, to
    /// compare them with those of Excel.
    #[test]
    #[ignore]
    fn workbooks_of_a_folder_as_pdf() {
        let Some(dir) = std::env::var_os("NEXIS_PDF_SAMPLES") else {
            return;
        };
        for file in fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "xlsx") {
                continue;
            }
            let (wb, _) = ed_xlsx::open(&fs::read(&path).unwrap()).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let pdf = sheets(wb, &[0], &name, (name.clone(), String::new())).unwrap();
            fs::write(path.with_extension("nexis.pdf"), pdf).unwrap();
        }
    }

    #[test]
    fn pictures_that_are_not_jpegs_are_decoded() {
        let bmp = bmp().bytes;
        let media = |kind: &str, bytes: &[u8]| Media {
            content_type: kind.into(),
            bytes: bytes.into(),
        };
        assert_eq!(
            picture(&media("image/bmp", &bmp)),
            Picture::rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255])
        );
        assert_eq!(picture(&media("image/png", b"junk")), None);
        assert_eq!(picture(&media("image/x-emf", &bmp)), None);
    }
}
