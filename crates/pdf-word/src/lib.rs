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
mod formulas;
mod grid;
mod layout;
mod lists;
mod mirror;
mod notes;
mod numbers;
mod page;
mod para;
mod png;
mod repeat;
mod styles;
mod tags;
mod text;
mod wrap;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ed_model::doc::{self, Doc, Media};
use ed_pdf_read::{
    Document, FieldKind, FontFile, FontRequest, Goal, Object, Picture, Renderer, text_string,
};

pub use cells::{CellTable, CellValue};

use build::Target;
use ed_render::Item;
use layout::Parts;
use page::{Area, Inset};
use styles::{Outline, squeezed};
use tags::Tags;

/// How sharp drawings are that become pictures, in pixels per point.
const DRAWING_SCALE: f64 = 2.5;
/// Files with at most as many pages are letters, invoices and the like.
const SHORT: usize = 3;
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
    formulas: usize,
    is_unread: bool,
    samples: fonts::Samples,
    /// The families of the fonts on the page.
    families: BTreeSet<Arc<str>>,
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
    fits: BTreeMap<fonts::Cut, i16>,
    lost: Lost,
}

/// What a document cannot show as the pages did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    /// Pages without text, such as scanned ones: each is a picture.
    pub scanned: usize,
    /// Drawings of lines and curves that became pictures.
    pub drawings: usize,
    /// Formulas that became pictures.
    pub formulas: usize,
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
        &check_boxes(document),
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
    let mut samples = fonts::Samples::default();
    let mut families = BTreeSet::new();
    let mut parts = Vec::with_capacity(read.len());
    for page in read {
        lost.scanned += usize::from(page.is_scanned);
        lost.drawings += page.drawings;
        lost.drawn_words += page.drawn_words;
        lost.formulas += page.formulas;
        lost.unread += usize::from(page.is_unread);
        samples.join(page.samples);
        families.extend(page.families);
        media.extend(page.media);
        parts.push(page.parts);
    }
    let fits = match &options.fonts {
        Some(find) => {
            learn_heights(&families, options, find);
            samples.fits(find)
        }
        None => BTreeMap::new(),
    };
    drop_useless_marks(&mut parts);
    mirror::level(&mut parts);
    let headers = [
        repeat::take(&mut parts, true),
        repeat::take(&mut parts, false),
    ];
    let notes = notes::take(&mut parts);
    let background = page_color(&parts);
    let mut words = text::Words::new(made_by_word(document));
    for line in parts.iter().flat_map(|page| &page.lines) {
        words.add(line);
    }
    let flat = parts.into_iter().map(|mut parts| flow::Page {
        width: parts.width,
        height: parts.height,
        notes: parts.notes,
        fixed: std::mem::take(&mut parts.fixed),
        bands: layout::bands(parts),
    });
    // Page 1 may come after a preface with numbers of its own.
    let restart = headers.iter().map(|own| own.offset).min().unwrap_or(0);
    let restart = usize::try_from(-restart).ok().filter(|page| *page > 0);
    let (sections, placed) = flow::flow(flat.collect(), restart);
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
        fits,
        lost,
    })
}

/// Reads how high the lines of the installed fonts are.
fn learn_heights(families: &BTreeSet<Arc<str>>, options: &Options, find: &Fonts) {
    for family in families {
        if !options.families.iter().any(|own| **own == **family) {
            continue;
        }
        let file = find(&fonts::installed(family, false, false));
        let measures = file.and_then(|file| ed_pdf_read::text_width(&file, ""));
        if let Some((_, [height, above])) = measures {
            fonts::learn(family, height, above);
        }
    }
}

/// The colour that most pages have.
fn page_color(pages: &[Parts]) -> Option<u32> {
    let mut counter = styles::Counter::new();
    for page in pages {
        counter.add(page.background, 1);
    }
    counter.most().flatten()
}

/// Cuts the formulas of a page out of its picture, and says how many.
fn cut_formulas(
    painted: &Picture,
    page: usize,
    sheet: &mut page::Sheet,
    media: &mut BTreeMap<String, Media>,
) -> usize {
    let mut insets: HashMap<u32, Inset> = HashMap::new();
    let mut count = 0;
    for (number, formula) in std::mem::take(&mut sheet.formulas).into_iter().enumerate() {
        let area = fitted(painted, formula.area, formula.limit).unwrap_or(formula.area);
        let Some(file) = cut(painted, area) else {
            continue;
        };
        let inset = Inset {
            page: page as u32,
            number: number as u32,
            width: area.width(),
            height: area.height(),
            below: area.y1,
        };
        media.insert(inset.key(), file);
        count += 1;
        if formula.is_inset {
            insets.insert(inset.number, inset);
        } else {
            sheet.shown.push(page::Shown {
                area,
                picture: Some(inset.key()),
                text: formula.text,
                is_under: false,
                beside: Vec::new(),
                has_all: false,
            });
        }
    }
    for piece in &mut sheet.pieces {
        for letter in &mut piece.letters {
            if let Some(own) = &mut letter.extras.inset
                && let Some(known) = insets.get(&own.number)
            {
                *own = Inset {
                    below: known.below - piece.y,
                    ..*known
                };
            }
        }
    }
    count
}

/// Moves the top and bottom of `area` to where its ink ends, but not over
/// `limit`.
fn fitted(picture: &Picture, area: Area, limit: Area) -> Option<Area> {
    let Picture::Rgba {
        width,
        height,
        pixels,
    } = picture
    else {
        return None;
    };
    let scale = DRAWING_SCALE as f32;
    let at = |v: f32, max: u32| (v * scale).clamp(0.0, max as f32) as usize;
    let (x0, x1) = (at(area.x0, *width), at(area.x1, *width));
    let (least, most) = (at(limit.y0, *height), at(limit.y1, *height));
    let is_clear = |y: usize| {
        let row = y * *width as usize;
        let Some(row) = pixels.get((row + x0) * 4..(row + x1) * 4) else {
            return true;
        };
        let Some(first) = row.get(..4) else {
            return true;
        };
        let mut pixels = row.chunks_exact(4);
        pixels.all(|own| own.iter().zip(first).all(|(a, b)| a.abs_diff(*b) < 24))
    };
    let (mut y0, mut y1) = (at(area.y0, *height), at(area.y1, *height));
    while y0 > least && !is_clear(y0) {
        y0 -= 1;
    }
    while y1 < most && !is_clear(y1) {
        y1 += 1;
    }
    while y0 + 1 < y1 && is_clear(y0) {
        y0 += 1;
    }
    while y1 > y0 + 1 && is_clear(y1) {
        y1 -= 1;
    }
    let room = 0.8;
    Some(Area {
        y0: (y0 as f32 / scale - room)
            .max(limit.y0.min(area.y0))
            .max(0.0),
        y1: ((y1 + 1) as f32 / scale + room).min(limit.y1.max(area.y1)),
        ..area
    })
}

/// The boxes to tick of a form by their pages, and whether they are ticked.
fn check_boxes(document: &Document) -> HashMap<usize, Vec<(Area, bool)>> {
    let mut out: HashMap<usize, Vec<(Area, bool)>> = HashMap::new();
    for field in document.fields() {
        if !matches!(field.kind, FieldKind::CheckBox | FieldKind::Radio) {
            continue;
        }
        for widget in &field.widgets {
            let Some(page) = widget.page else { continue };
            let area = area_in_view(document, page, &widget.rect);
            if (4.0..24.0).contains(&area.width()) && (4.0..24.0).contains(&area.height()) {
                out.entry(page).or_default().push((area, widget.checked));
            }
        }
    }
    out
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
        rulers: options.fonts.clone().map(fonts::Rulers::new),
        fits: whole.fits,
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
    boxes: &HashMap<usize, Vec<(Area, bool)>>,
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
                boxes.get(&(pages.start + index)).map_or(&[], Vec::as_slice),
                tags,
                count <= SHORT,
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
    boxes: &[(Area, bool)],
    tags: &Tags,
    is_short: bool,
) -> Result<Read, Error> {
    // A page that cannot be read is no reason to lose the others.
    let parts = renderer.parts(page).ok();
    let is_unread = parts.is_none();
    let mut sheet = match parts {
        Some(parts) => page::read(parts, links, boxes, &options.families, is_short),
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
    let samples = std::mem::take(&mut sheet.samples);
    let families = sheet.looks.iter().map(|look| look.family.clone()).collect();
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
            None if shown.is_under => {
                let mut view = renderer.drawings(page, DRAWING_SCALE)?;
                if !shown.has_all {
                    only_drawings(&mut view.list.items);
                }
                cut(&renderer.paint(&view), shown.area)
            }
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
    let mut formulas = 0;
    if !sheet.formulas.is_empty() {
        let painted = match painted {
            Some(painted) => painted,
            None => {
                let view = renderer.page(page, DRAWING_SCALE)?;
                renderer.paint(&view)
            }
        };
        formulas = cut_formulas(&painted, page, &mut sheet, &mut media);
    }
    Ok(Read {
        parts: layout::parts(sheet),
        media,
        is_scanned,
        drawings,
        drawn_words,
        formulas,
        is_unread,
        samples,
        families,
    })
}

/// Leaves out text, pictures, and what tables are made of.
fn only_drawings(items: &mut Vec<Item>) {
    items.retain_mut(|item| match item {
        Item::Path { cmds, .. } => !page::is_line(cmds, DRAWING_SCALE as f32),
        Item::Layer(layer) => {
            only_drawings(&mut layer.items);
            !layer.items.is_empty()
        }
        _ => false,
    });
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
            let area = area_in_view(document, page, &link.rect);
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

fn area_in_view(document: &Document, page: usize, rect: &ed_pdf_read::Rect) -> Area {
    let corners = [[rect.x0, rect.y0], [rect.x1, rect.y1]];
    let [a, b] = corners.map(|corner| to_view(document, page, corner));
    Area {
        x0: a[0].min(b[0]),
        y0: a[1].min(b[1]),
        x1: a[0].max(b[0]),
        y1: a[1].max(b[1]),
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
