//! PDF files as Word documents that can be edited.
//!
//! [`convert`] makes a document of the pages of a file: paragraphs joined
//! from their lines, headings, lists, tables, columns, pictures, links,
//! headers and footers. [`tables`] gives the tables alone, as rows of text
//! and numbers. A PDF file only says where each letter stands, so all
//! of this is worked out from the places and looks of the letters, and from
//! the structure that some programs add to the file.
//!
//! A page is read in these steps, each in its own module: `page` takes the
//! letters and lines, `grid` finds ruled tables and frames, `layout` makes
//! lines and columns, `para` paragraphs. Then `repeat` finds the headers,
//! `notes` the footnotes and endnotes, `flow` puts the pages together,
//! `styles` finds the headings, and `build` writes the document.
//!
//! How much is lost is measured with `tests/support/compare.py`, on files
//! that `tests/support/samples.ps1` makes with Word.
//!
//! Still open:
//! - A header that changes from chapter to chapter is taken for text.
//! - A row of a table that goes on over a page is told from two rows only if
//!   the file has structure, or if a word goes on and other cells are empty.
//! - Footnotes below each column of a page stay text, and so do notes at
//!   the end of a chapter.
//! - Files without structure that Word did not write may get headings one
//!   level off, and a few lines with tabs become a table if there are many.
//! - Text from right to left keeps the order in which it is drawn.
//! - The letters of Devanagari text come out right only if the font is given
//!   by [`Options::fonts`] or the file states them well. Fonts with letters
//!   in the place of others, such as Preeti, give what the file says.

mod build;
mod cells;
mod flow;
mod fonts;
mod grid;
mod layout;
mod lists;
mod notes;
mod numbers;
mod page;
mod para;
mod png;
mod repeat;
mod styles;
mod tags;
mod text;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ed_model::doc::{self, Doc, Media};
use ed_pdf_read::{Document, FontFile, FontRequest, Goal, Object, Picture, Renderer, text_string};

pub use cells::{CellTable, CellValue};

use build::Target;
use layout::Parts;
use page::Area;
use styles::{Outline, squeezed};
use tags::Tags;

/// How sharp drawings are that become pictures, in pixels per point.
const DRAWING_SCALE: f64 = 2.5;
/// Threads that read pages.
const MAX_THREADS: usize = 4;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Pdf(#[from] ed_pdf_read::Error),
    #[error("the document could not be made: {0}")]
    Doc(#[from] doc::DocError),
    #[error("stopped")]
    Stopped,
}

/// Finds an installed font.
pub type Fonts = Arc<dyn Fn(&FontRequest) -> Option<FontFile> + Send + Sync>;

#[derive(Clone, Default)]
pub struct Options {
    /// The pages to read, counted from 0; all without this.
    pub pages: Option<Range<usize>>,
    /// The families of fonts that the program has, for their exact names.
    pub families: Vec<String>,
    /// Finds fonts that are not in the file.
    pub fonts: Option<Fonts>,
}

/// Says how many pages are done; `false` stops.
pub type Progress<'a> = &'a (dyn Fn(usize) -> bool + Sync);

/// A page taken apart, with its pictures as files.
struct Read {
    parts: Parts,
    media: BTreeMap<String, Media>,
    is_scanned: bool,
    drawings: usize,
    drawn_words: usize,
    is_unread: bool,
}

/// The pages as one text.
struct Whole {
    sections: Vec<flow::Section>,
    placed: Vec<flow::Placed>,
    headers: [repeat::Headers; 2],
    media: BTreeMap<String, Media>,
    words: text::Words,
    links: Links,
    tags: Tags,
    pages: Range<usize>,
    notes: notes::Notes,
    background: Option<u32>,
    lost: Lost,
}

/// What a document cannot show as the pages did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    /// Pages without text, such as scanned ones: each is a picture.
    pub scanned: usize,
    /// Drawings of lines and curves that became pictures.
    pub drawings: usize,
    /// Fields of forms that became text.
    pub fields: usize,
    /// Comments and marks that readers put on the pages.
    pub remarks: usize,
    /// Words in drawings, which are parts of the pictures.
    pub drawn_words: usize,
    /// Pages of which nothing could be read.
    pub unread: usize,
    /// The file ends too early, as after a download that broke off.
    pub is_cut: bool,
}

fn read(document: &Arc<Document>, options: &Options, progress: Progress) -> Result<Whole, Error> {
    let pages = range(document, options);
    let mut links = Links::default();
    let page_links: Vec<Vec<(Area, u32)>> = pages
        .clone()
        .map(|page| links.of_page(document, page))
        .collect::<Result<_, _>>()?;
    let tags = Tags::read(document);
    let read = read_pages(
        document,
        options,
        pages.clone(),
        &page_links,
        &tags,
        progress,
    )?;

    let mut media = BTreeMap::new();
    let mut lost = Lost {
        fields: document.fields().len(),
        remarks: remarks(document, &pages),
        is_cut: document.is_cut_off(),
        ..Lost::default()
    };
    let mut parts = Vec::with_capacity(read.len());
    for page in read {
        lost.scanned += usize::from(page.is_scanned);
        lost.drawings += page.drawings;
        lost.drawn_words += page.drawn_words;
        lost.unread += usize::from(page.is_unread);
        media.extend(page.media);
        parts.push(page.parts);
    }
    drop_useless_marks(&mut parts);
    let headers = [
        repeat::take(&mut parts, true),
        repeat::take(&mut parts, false),
    ];
    let notes = notes::take(&mut parts);
    parts.iter_mut().for_each(layout::place_turned);
    let background = page_color(&parts);
    let mut words = text::Words::new(made_by_word(document));
    for line in parts.iter().flat_map(|page| &page.lines) {
        words.add(line);
    }
    let flat = parts.into_iter().map(|parts| flow::Page {
        width: parts.width,
        height: parts.height,
        notes: parts.notes,
        bands: layout::bands(parts),
    });
    let (sections, placed) = flow::flow(flat.collect());
    Ok(Whole {
        sections,
        placed,
        headers,
        media,
        words,
        links,
        tags,
        pages,
        notes,
        background,
        lost,
    })
}

/// The colour that most pages have.
fn page_color(pages: &[Parts]) -> Option<u32> {
    let mut counter = styles::Counter::new();
    for page in pages {
        counter.add(page.background, 1);
    }
    counter.most().flatten()
}

/// How many comments and marks there are; links and fields are none.
fn remarks(document: &Document, pages: &Range<usize>) -> usize {
    let all = pages
        .clone()
        .filter_map(|page| document.annotations(page).ok());
    all.map(|own| own.len()).sum()
}

/// Makes a Word document of a PDF file.
pub fn convert(
    document: &Arc<Document>,
    options: &Options,
    progress: Progress,
) -> Result<Doc, Error> {
    Ok(convert_and_tell(document, options, progress)?.0)
}

/// The same, with what the document lost on the way.
pub fn convert_and_tell(
    document: &Arc<Document>,
    options: &Options,
    progress: Progress,
) -> Result<(Doc, Lost), Error> {
    let whole = read(document, options, progress)?;
    let outline: Vec<Outline> = document
        .bookmarks()
        .into_iter()
        .map(|bookmark| Outline {
            depth: bookmark.depth,
            title: squeezed(&bookmark.title),
        })
        .filter(|entry| !entry.title.is_empty())
        .collect();
    let styles = styles::styles(&whole.placed, &outline, &whole.tags.headings);
    let targets = whole.links.targets(document, &whole.pages);
    let doc = build::build(build::Input {
        sections: whole.sections,
        placed: whole.placed,
        styles,
        headers: whole.headers,
        targets,
        media: whole.media,
        words: whole.words,
        properties: properties(document),
        notes: whole.notes,
        background: whole.background,
    })?;
    Ok((doc, whole.lost))
}

/// The tables on the pages of [`Options::pages`], for copying them into a
/// spreadsheet. A table that goes on on the next page is one.
pub fn tables(
    document: &Arc<Document>,
    options: &Options,
    progress: Progress,
) -> Result<Vec<CellTable>, Error> {
    let whole = read(document, options, progress)?;
    let mut tables = cells::tables(&whole.placed, &whole.words);
    for table in &mut tables {
        table.page += whole.pages.start;
    }
    Ok(tables)
}

/// Some programs call each line a paragraph.
fn drop_useless_marks(pages: &mut [Parts]) {
    let (mut same, mut other) = (0, 0);
    for pair in pages.iter().flat_map(|page| page.lines.windows(2)) {
        let is_next = pair[1].y - pair[0].y < pair[1].size * 1.6
            && (pair[0].x0 - pair[1].x0).abs() < 1.0
            && (pair[0].size - pair[1].size).abs() < 0.3;
        if let (true, Some(a), Some(b)) = (is_next, pair[0].mark(), pair[1].mark()) {
            if a == b { same += 1 } else { other += 1 }
        }
    }
    if other > 20 && other > same * 5 {
        let lines = pages.iter_mut().flat_map(|page| &mut page.lines);
        lines
            .flat_map(|line| &mut line.chunks)
            .for_each(|chunk| chunk.mark = None);
    }
}

fn range(document: &Document, options: &Options) -> Range<usize> {
    let count = document.page_count();
    match &options.pages {
        Some(pages) => pages.start.min(count)..pages.end.min(count).max(pages.start.min(count)),
        None => 0..count,
    }
}

fn renderer(document: &Arc<Document>, options: &Options) -> Renderer {
    let renderer = Renderer::new(document.clone());
    match options.fonts.clone() {
        Some(fonts) => renderer.with_fonts(Box::new(move |request| fonts(request))),
        None => renderer,
    }
}

/// Reads pages on several threads.
fn read_pages(
    document: &Arc<Document>,
    options: &Options,
    pages: Range<usize>,
    links: &[Vec<(Area, u32)>],
    tags: &Tags,
    progress: Progress,
) -> Result<Vec<Read>, Error> {
    let count = pages.len();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = threads.min(MAX_THREADS).min(count.div_ceil(8)).max(1);
    let done = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    // Neighbouring pages share fonts and pictures.
    let size = count.div_ceil(threads).max(1);
    let work = |from: usize| -> Result<Vec<Read>, Error> {
        let mut renderer = renderer(document, options);
        let mut out = Vec::new();
        for (index, links) in links.iter().enumerate().skip(from).take(size) {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            out.push(read_page(
                &mut renderer,
                options,
                pages.start + index,
                links,
                tags,
            )?);
            if !progress(done.fetch_add(1, Ordering::Relaxed) + 1) {
                stop.store(true, Ordering::Relaxed);
                return Err(Error::Stopped);
            }
        }
        Ok(out)
    };
    let results: Vec<Result<Vec<Read>, Error>> = std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = (0..count)
            .step_by(size)
            .map(|from| scope.spawn(move || work(from)))
            .collect();
        let results = handles.into_iter().map(|handle| match handle.join() {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        });
        results.collect()
    });
    let mut out = Vec::with_capacity(count);
    for result in results {
        out.extend(result?);
    }
    Ok(out)
}

fn read_page(
    renderer: &mut Renderer,
    options: &Options,
    page: usize,
    links: &[(Area, u32)],
    tags: &Tags,
) -> Result<Read, Error> {
    // A page that cannot be read is no reason to lose the others.
    let parts = renderer.parts(page).ok();
    let is_unread = parts.is_none();
    let mut sheet = match parts {
        Some(parts) => page::read(parts, links, &options.families),
        None => page::Sheet {
            width: 612.0,
            height: 792.0,
            ..page::Sheet::default()
        },
    };
    for piece in sheet.pieces.iter_mut().chain(&mut sheet.turned) {
        piece.mark = piece.mark.and_then(|mark| tags.paragraph(page, mark));
    }
    let texts = tags.pictures.get(&page);
    if let Some(texts) = texts.filter(|texts| texts.len() == sheet.shown.len()) {
        for (shown, text) in sheet.shown.iter_mut().zip(texts) {
            shown.text.clone_from(text);
        }
    }
    let mut media = BTreeMap::new();
    let is_scan = sheet.is_scan;
    let size = sheet.width * sheet.height;
    let has_text = !sheet.pieces.is_empty() || !sheet.turned.is_empty();
    let drawn_words = sheet.drawn_words;
    let is_scanned = !has_text
        && sheet
            .shown
            .iter()
            .any(|shown| shown.area.width() * shown.area.height() > size * 0.5);
    let drawings = sheet.shown.iter().filter(|s| s.picture.is_none()).count();
    // The picture of a scanned page is not needed when its text is there.
    sheet.shown.retain(|shown| {
        !has_text || !is_scan || shown.area.width() * shown.area.height() < size * 0.8
    });
    let mut painted = None;
    for (index, shown) in sheet.shown.iter_mut().enumerate() {
        let known = shown
            .picture
            .as_ref()
            .and_then(|key| sheet.pictures.get(key));
        let file = match known {
            Some(Picture::Jpeg(bytes)) => Some(Media {
                content_type: "image/jpeg".into(),
                bytes: bytes.clone(),
            }),
            Some(Picture::Rgba {
                width,
                height,
                pixels,
            }) => Some(png(*width, *height, pixels)),
            None => {
                if painted.is_none() {
                    let view = renderer.page(page, DRAWING_SCALE)?;
                    painted = Some(renderer.paint(&view));
                }
                painted
                    .as_ref()
                    .and_then(|picture| cut(picture, shown.area))
            }
        };
        let key = match &shown.picture {
            Some(key) if known.is_some() => key.clone(),
            _ => format!("drawing-{}-{index}", page + 1),
        };
        shown.picture = file.map(|file| {
            media.entry(key.clone()).or_insert(file);
            key
        });
    }
    sheet.shown.retain(|shown| shown.picture.is_some());
    Ok(Read {
        parts: layout::parts(sheet),
        media,
        is_scanned,
        drawings,
        drawn_words,
        is_unread,
    })
}

fn png(width: u32, height: u32, pixels: &[u8]) -> Media {
    Media {
        content_type: "image/png".into(),
        bytes: png::encode(width, height, pixels).into(),
    }
}

/// A part of a painted page.
fn cut(picture: &Picture, area: Area) -> Option<Media> {
    let Picture::Rgba {
        width,
        height,
        pixels,
    } = picture
    else {
        return None;
    };
    let at = |v: f32, max: u32| (f64::from(v) * DRAWING_SCALE).clamp(0.0, f64::from(max)) as usize;
    let (x0, x1) = (at(area.x0, *width), at(area.x1 + 0.4, *width));
    let (y0, y1) = (at(area.y0, *height), at(area.y1 + 0.4, *height));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        let row = y * *width as usize;
        out.extend_from_slice(pixels.get((row + x0) * 4..(row + x1) * 4)?);
    }
    Some(png((x1 - x0) as u32, (y1 - y0) as u32, &out))
}

#[derive(Default)]
struct Links {
    goals: Vec<Goal>,
}

impl Links {
    fn of_page(&mut self, document: &Document, page: usize) -> Result<Vec<(Area, u32)>, Error> {
        let links = document.links(page)?;
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(links.len());
        for link in links {
            let corners = [[link.rect.x0, link.rect.y0], [link.rect.x1, link.rect.y1]];
            let [a, b] = corners.map(|corner| to_view(document, page, corner));
            let area = Area {
                x0: a[0].min(b[0]),
                y0: a[1].min(b[1]),
                x1: a[0].max(b[0]),
                y1: a[1].max(b[1]),
            };
            // A link over two lines is two with one goal.
            if self.goals.last() != Some(&link.goal) {
                self.goals.push(link.goal);
            }
            out.push((area, self.goals.len() as u32 - 1));
        }
        Ok(out)
    }

    fn targets(self, document: &Document, pages: &Range<usize>) -> Vec<Target> {
        let goals = self.goals.into_iter().map(|goal| match goal {
            Goal::Address(address) => Target::Address(address),
            Goal::Page { index, at } => {
                let y = at[1].map_or(0.0, |y| to_view(document, index, [0.0, y])[1]);
                Target::Place(index.saturating_sub(pages.start), y.max(0.0))
            }
        });
        goals.collect()
    }
}

fn to_view(document: &Document, page: usize, point: [f64; 2]) -> [f32; 2] {
    let place = document.to_view(page, 1.0, point);
    place.unwrap_or([0.0; 2]).map(|v| v as f32)
}

/// Word divides no words, so that a hyphen at the end of a line is one of the
/// text.
fn made_by_word(document: &Document) -> bool {
    let is_word = |key| info(document, key).contains("Word");
    is_word("Producer") || is_word("Creator")
}

fn info(document: &Document, key: &str) -> String {
    let info = document.lookup(document.trailer(), "Info").ok();
    let info = info.as_ref().and_then(Object::as_dict);
    let value = info.and_then(|info| document.lookup(info, key).ok());
    let text = value.as_ref().and_then(Object::as_string).map(text_string);
    doc::clean_text(&text.unwrap_or_default())
}

fn properties(document: &Document) -> doc::Properties {
    // D:20261222083000+05'45' and shorter.
    let time = |key| {
        let text = info(document, key);
        let digits = text.trim_start_matches("D:");
        let part = |from: usize, to: usize| digits.get(from..to).unwrap_or("");
        let time = format!(
            "{}-{}-{}T{}:{}:{}Z",
            part(0, 4),
            part(4, 6),
            part(6, 8),
            part(8, 10),
            part(10, 12),
            part(12, 14)
        );
        if doc::is_utc_time(&time) {
            time
        } else {
            String::new()
        }
    };
    doc::Properties {
        title: info(document, "Title"),
        subject: info(document, "Subject"),
        author: info(document, "Author"),
        keywords: info(document, "Keywords"),
        created: time("CreationDate"),
        ..doc::Properties::default()
    }
}
