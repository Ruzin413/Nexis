//! What is printed: the pages of a copy of what is open, laid out anew on
//! the thread that draws them, so that the window stays free.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ed_editor::rich::{DocEditor, PageBox};
use ed_grid::{Book, PageAbout, SheetPages};
use ed_model::doc::{Doc, Media};
use ed_model::sheet::{CellRange, Fit, PageSetup, Paper, Workbook};
use ed_model::slides::{Presentation, SlideId};
use ed_pdf_read::Document;
use ed_render::{Affine, Color, FontId, Item, PathCmd, Point, Rect};
use ed_slides::Renderer;
use ed_text::{Shaper, TextShaper};
use gpui::{Image, SvgRenderer};

use super::layout::Side;
use crate::canvas::{Area, Artist, Canvas, Picture, Sources};
use crate::paint::image_format;
use crate::pdf_export::content_type;
use crate::pdf_view::draw::Drawer;
use crate::pdf_view::file::Placement;

/// A pixel of our pages is 1/96 inch, a point 1/72.
const POINTS: f32 = 0.75;
const BLACK: Color = Color(0xFF);
const FAINT: Color = Color(0x9A9A_9AFF);
/// Size and line pitch of the notes below a slide, in points.
const NOTES: (f32, f32) = (12.0, 16.0);

/// What to print, as it was when printing was asked for.
pub enum Source {
    Word(Box<Doc>),
    /// Slides that are not hidden.
    Slides(Box<Presentation>),
    Sheets(Box<Sheets>),
    Pdf(Arc<Document>),
}

pub struct Sheets {
    pub workbook: Arc<Workbook>,
    pub which: Vec<usize>,
    /// Only these cells of the sheet.
    pub only: Option<(usize, CellRange)>,
    pub change: Change,
    pub file: String,
    pub folder: String,
}

/// What is other than in the page setup of the sheets, for one print.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    pub paper: Option<Paper>,
    pub landscape: Option<bool>,
    pub scaling: Scaling,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scaling {
    /// As the sheet says.
    #[default]
    Own,
    Actual,
    OnePage,
    AllColumns,
    AllRows,
}

impl Change {
    fn apply(&self, page: &mut PageSetup) {
        if let Some(paper) = self.paper {
            page.paper = paper;
        }
        if let Some(landscape) = self.landscape {
            page.landscape = landscape;
        }
        let (wide, tall) = match self.scaling {
            Scaling::Own => return,
            Scaling::Actual => {
                (page.fit.on, page.scale) = (false, 100);
                return;
            }
            Scaling::OnePage => (1, 1),
            Scaling::AllColumns => (1, 0),
            Scaling::AllRows => (0, 1),
        };
        page.fit = Fit {
            on: true,
            wide,
            tall,
        };
    }
}

enum Inner {
    Word {
        editor: Box<DocEditor<TextShaper>>,
        pages: Vec<PageBox>,
        media: Arc<BTreeMap<String, Media>>,
    },
    Slides {
        pres: Box<Presentation>,
        renderer: Box<Renderer<TextShaper>>,
        ids: Vec<SlideId>,
    },
    Sheets {
        book: Box<Book>,
        /// The sheet of each page and the place of the page in it.
        pages: Vec<(usize, usize)>,
        divided: Vec<(usize, SheetPages, PageAbout)>,
    },
    Pdf(Box<Drawer>),
}

/// The page drawn last, for its other bands.
#[derive(Default)]
struct Shown {
    page: Option<usize>,
    items: Vec<Item>,
    media: BTreeMap<String, Media>,
    /// Pictures decoded, as large as they were needed.
    pictures: HashMap<String, Option<Picture>>,
}

/// The pages of a [`Source`], ready to be drawn at any size.
pub struct Pages {
    inner: Inner,
    shaper: TextShaper,
    artist: Artist,
    shown: Shown,
    /// Points.
    sizes: Vec<(f32, f32)>,
}

/// Pictures and letters of a document, for a canvas.
pub(crate) struct FromMedia<'a> {
    pub media: &'a BTreeMap<String, Media>,
    pub pictures: &'a mut HashMap<String, Option<Picture>>,
    pub shaper: &'a TextShaper,
}

impl Sources for FromMedia<'_> {
    fn picture(&mut self, media: &str, width: f32, height: f32) -> Option<Picture> {
        if let Some(known) = self.pictures.get(media) {
            return known.clone();
        }
        let picture = self.media.get(media).and_then(|m| {
            let image = Image::from_bytes(image_format(&m.content_type)?, m.bytes.to_vec());
            let image = image.to_image_data(SvgRenderer::new(Arc::new(()))).ok()?;
            Some(Picture::from_image(&image)?.reduced(width, height))
        });
        self.pictures.insert(media.to_owned(), picture.clone());
        picture
    }

    fn outline(&mut self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.shaper.outline(font, glyph, size)
    }
}

impl Pages {
    /// Lays the pages out. Slow for a long document: not for the window's
    /// thread.
    pub fn new(source: Source) -> Result<Pages, String> {
        let shaper = || crate::fonts::shaper().map_err(|e| e.to_string());
        let mut sizes = Vec::new();
        let inner = match source {
            Source::Word(doc) => {
                let media = Arc::new(doc.media.clone());
                let mut editor = Box::new(DocEditor::new(shaper()?, *doc));
                editor.set_cursor_visible(false);
                editor.lay_out_all();
                let pages = editor.page_list();
                sizes.extend(pages.iter().map(|p| (p.width * POINTS, p.height * POINTS)));
                Inner::Word {
                    editor,
                    pages,
                    media,
                }
            }
            Source::Slides(pres) => {
                let shown = |id: &&SlideId| pres.slide(**id).is_some_and(|s| !s.hidden);
                let ids: Vec<SlideId> = pres.slide_ids().iter().filter(shown).copied().collect();
                let mut renderer = Box::new(Renderer::new(shaper()?));
                let first = ids.first().and_then(|id| renderer.scene(&pres, *id));
                let size = first.map_or((720.0, 540.0), |s| (s.width * POINTS, s.height * POINTS));
                sizes = vec![size; ids.len()];
                Inner::Slides {
                    pres,
                    renderer,
                    ids,
                }
            }
            Source::Sheets(sheets) => {
                let mut workbook = Arc::unwrap_or_clone(sheets.workbook);
                for &sheet in &sheets.which {
                    if let Some(sheet) = workbook.sheets.get_mut(sheet) {
                        sheets.change.apply(&mut sheet.page);
                    }
                }
                if let Some((sheet, cells)) = sheets.only {
                    workbook.names = workbook.with_print_area(sheet, &[cells]);
                }
                let book = Box::new(Book::as_it_is(workbook));
                let shaper = shaper()?;
                let mut divided = Vec::new();
                let mut pages = Vec::new();
                let mut first = 1;
                for &sheet in &sheets.which {
                    let Some(setup) = book.sheet(sheet).map(|s| s.page.page_size()) else {
                        continue;
                    };
                    let of_sheet = book.pages(sheet, &shaper);
                    let about = PageAbout {
                        file: sheets.file.clone(),
                        folder: sheets.folder.clone(),
                        first: Some(first),
                        total: None,
                    };
                    first += of_sheet.count() as i64;
                    let count = of_sheet.count();
                    pages.extend((0..count).map(|i| (divided.len(), i)));
                    sizes.extend(vec![(setup.0 as f32, setup.1 as f32); count]);
                    divided.push((sheet, of_sheet, about));
                }
                for d in &mut divided {
                    d.2.total = Some(pages.len());
                }
                Inner::Sheets {
                    book,
                    pages,
                    divided,
                }
            }
            Source::Pdf(document) => {
                for i in 0..document.page_count() {
                    // As large as the viewer shows it.
                    let size = document.page(i).ok().map(|page| {
                        let placed = Placement::of(&document, &page);
                        (placed.width, placed.height)
                    });
                    sizes.push(size.unwrap_or((595.0, 842.0)));
                }
                Inner::Pdf(Box::new(Drawer::new(document)))
            }
        };
        Ok(Pages {
            inner,
            shaper: shaper()?,
            artist: Artist::default(),
            shown: Shown::default(),
            sizes,
        })
    }

    /// The pages in points.
    pub fn sizes(&self) -> &[(f32, f32)] {
        &self.sizes
    }

    fn prepare(&mut self, page: usize) {
        if self.shown.page == Some(page) {
            return;
        }
        let (items, media) = match &mut self.inner {
            Inner::Word {
                editor,
                pages,
                media,
            } => match pages.get(page) {
                Some(page) => (editor.print_page(page).items, (**media).clone()),
                None => Default::default(),
            },
            Inner::Slides {
                pres,
                renderer,
                ids,
            } => {
                let scene = ids.get(page).and_then(|id| renderer.scene(pres, *id));
                let items = scene.map(|s| s.items.clone()).unwrap_or_default();
                (items, pres.media.clone())
            }
            Inner::Sheets {
                book,
                pages,
                divided,
            } => {
                let drawn = pages.get(page).and_then(|&(part, index)| {
                    let (sheet, of_sheet, about) = &divided[part];
                    book.draw_page(*sheet, of_sheet, index, about, &self.shaper)
                });
                let drawn = drawn.unwrap_or_default();
                let media = drawn.media.into_iter().filter_map(|(key, bytes)| {
                    let content_type = content_type(&bytes)?.to_owned();
                    Some((
                        key,
                        Media {
                            content_type,
                            bytes,
                        },
                    ))
                });
                (drawn.list.items, media.collect())
            }
            Inner::Pdf(_) => Default::default(),
        };
        self.shown = Shown {
            page: Some(page),
            items,
            media,
            pictures: HashMap::new(),
        };
    }

    fn notes(&self, page: usize) -> Option<&str> {
        match &self.inner {
            Inner::Slides { pres, ids, .. } => pres.slide(*ids.get(page)?)?.notes.as_deref(),
            _ => None,
        }
    }

    /// Draws a part of one side of a sheet, `area` in dots of which there
    /// are `scale.0` across and `scale.1` down to a point.
    pub fn draw(&mut self, side: &Side, scale: (f32, f32), area: Area) -> Canvas {
        let mut canvas = Canvas::new(area, Color(0xFFFF_FFFF));
        for placed in &side.pages {
            let at = placed.at;
            let on_paper = Rect::new(
                at.x * scale.0,
                at.y * scale.1,
                at.w * scale.0,
                at.h * scale.1,
            );
            let Some(seen) = Area::around(on_paper).overlap(&area) else {
                continue;
            };
            // On a canvas of its own: what sticks out of a page is cut.
            let mut part = Canvas::new(seen, Color(0xFFFF_FFFF));
            let size = self.sizes.get(placed.page).copied().unwrap_or((1.0, 1.0));
            let (sx, sy) = (on_paper.w / size.0.max(1.0), on_paper.h / size.1.max(1.0));
            if let Inner::Pdf(drawer) = &mut self.inner {
                drawer.draw_on(placed.page, (sx, sy), (on_paper.x, on_paper.y), &mut part);
            } else {
                self.prepare(placed.page);
                let map = Affine([sx * POINTS, 0.0, 0.0, sy * POINTS, on_paper.x, on_paper.y]);
                let mut sources = FromMedia {
                    media: &self.shown.media,
                    pictures: &mut self.shown.pictures,
                    shaper: &self.shaper,
                };
                self.artist
                    .draw(&self.shown.items, &map, &mut part, &mut sources);
            }
            canvas.paint(&part);
        }
        let extra = self.around(side);
        if !extra.is_empty() {
            let map = Affine([scale.0, 0.0, 0.0, scale.1, 0.0, 0.0]);
            let mut sources = FromMedia {
                media: &BTreeMap::new(),
                pictures: &mut HashMap::new(),
                shaper: &self.shaper,
            };
            self.artist.draw(&extra, &map, &mut canvas, &mut sources);
        }
        canvas
    }

    /// Frames, lines for writing and notes, in points.
    fn around(&self, side: &Side) -> Vec<Item> {
        let mut out = Vec::new();
        let mut line = |from: (f32, f32), to: (f32, f32), color| {
            out.push(Item::Line {
                from: Point::new(from.0, from.1),
                to: Point::new(to.0, to.1),
                width: 0.5,
                color,
            });
        };
        for r in side.pages.iter().filter(|p| p.frame).map(|p| p.at) {
            let (right, bottom) = (r.x + r.w, r.y + r.h);
            line((r.x, r.y), (right, r.y), BLACK);
            line((r.x, bottom), (right, bottom), BLACK);
            line((r.x, r.y), (r.x, bottom), BLACK);
            line((right, r.y), (right, bottom), BLACK);
        }
        for r in &side.lines {
            let mut y = r.y + 24.0;
            while y <= r.y + r.h {
                line((r.x, y), (r.x + r.w, y), FAINT);
                y += 24.0;
            }
        }
        if let (Some(room), Some(page)) = (side.notes, side.pages.first())
            && let Some(text) = self.notes(page.page)
        {
            out.extend(written(&self.shaper, text, room));
        }
        out
    }
}

/// Text in lines inside `room`; what does not fit is left out.
fn written(shaper: &TextShaper, text: &str, room: Rect) -> Vec<Item> {
    let (size, pitch) = NOTES;
    let mut out = Vec::new();
    let mut y = room.y + size;
    for paragraph in text.lines() {
        let mut rest = paragraph;
        loop {
            // The longest start that fits, at least one part.
            let ends = shaper.line_breaks(rest);
            let fits = |end: usize| shaper.shape(rest[..end].trim_end(), size).width <= room.w;
            let count = ends
                .partition_point(|end| *end <= rest.len() && fits(*end))
                .max(1);
            let end = match ends.get(count - 1) {
                Some(end) if count <= ends.len() => *end,
                _ => rest.len(),
            };
            let end = if fits(rest.len()) { rest.len() } else { end };
            if y > room.y + room.h {
                return out;
            }
            out.push(Item::Glyphs {
                origin: Point::new(room.x, y),
                size,
                color: BLACK,
                glyphs: shaper.shape(rest[..end].trim_end(), size).glyphs,
            });
            y += pitch;
            rest = &rest[end..];
            if rest.is_empty() || end == 0 {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
