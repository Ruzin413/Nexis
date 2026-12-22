//! Draws the pages of a file into pictures, away from the window's thread.

use std::collections::HashMap;
use std::sync::Arc;

use ed_pdf_read::{Document, PageView, Renderer};
use ed_render::{Affine, Color, FontId, PathCmd};
use gpui::RenderImage;

use super::fonts;
use crate::canvas::{Area, Artist, Canvas, Picture, Sources};

/// Largest side of one drawn part of a page, in device pixels: the size of
/// GPUI's textures.
pub const TILE: usize = 1024;
/// Pages whose display list is kept, for their other parts.
const MAX_PAGES: usize = 3;
/// Bytes of decoded pictures kept with these pages.
const MAX_PICTURES: usize = 96 << 20;

/// How a page is cut into parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
}

impl Grid {
    /// `width` and `height` in points, `scale` in device pixels a point.
    pub fn new(width: f32, height: f32, scale: f32) -> Grid {
        let side = |v: f32| ((v * scale).round() as usize).clamp(1, 1 << 20);
        Grid {
            width: side(width),
            height: side(height),
        }
    }

    pub fn columns(&self) -> usize {
        self.width.div_ceil(TILE)
    }

    pub fn rows(&self) -> usize {
        self.height.div_ceil(TILE)
    }

    pub fn area(&self, column: usize, row: usize) -> Area {
        let (left, top) = (column * TILE, row * TILE);
        Area {
            left: left as i32,
            top: top as i32,
            width: TILE.min(self.width.saturating_sub(left)),
            height: TILE.min(self.height.saturating_sub(top)),
        }
    }
}

/// A page made ready to be drawn at one scale.
struct Ready {
    page: usize,
    scale: u32,
    view: PageView,
    /// Its pictures in the size they are shown in.
    pictures: HashMap<String, Option<Picture>>,
}

pub struct Drawer {
    renderer: Renderer,
    artist: Artist,
    ready: Vec<Ready>,
}

/// A drawn part of a page.
pub struct Drawn {
    pub image: Arc<RenderImage>,
    pub bytes: usize,
    /// The whole page is there: nothing on it was damaged, unknown or too
    /// much.
    pub complete: bool,
}

struct FromPage<'a> {
    renderer: &'a Renderer,
    view: &'a PageView,
    pictures: &'a mut HashMap<String, Option<Picture>>,
}

impl Sources for FromPage<'_> {
    fn picture(&mut self, media: &str, width: f32, height: f32) -> Option<Picture> {
        if let Some(picture) = self.pictures.get(media) {
            return picture.clone();
        }
        let source = self.view.pictures.get(media)?.decoded();
        let picture = source.and_then(|picture| match picture {
            ed_pdf_read::Picture::Rgba {
                width: w,
                height: h,
                pixels,
            } => Some(Picture::from_rgba(w, h, &pixels)?.reduced(width, height)),
            ed_pdf_read::Picture::Jpeg(_) => None,
        });
        self.pictures.insert(media.to_owned(), picture.clone());
        picture
    }

    fn outline(&mut self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.renderer.outline(font, glyph, size)
    }
}

impl Drawer {
    pub fn new(document: Arc<Document>) -> Drawer {
        let renderer = Renderer::new(document)
            .with_fonts(Box::new(fonts::stand_in))
            .with_glyph_runs(FontId(0));
        Drawer {
            renderer,
            artist: Artist::default(),
            ready: Vec::new(),
        }
    }

    /// The page's display list at `scale`, made only once in a row.
    fn prepare(&mut self, page: usize, scale: f32) -> Option<()> {
        let key = scale.to_bits();
        let known = self
            .ready
            .iter()
            .position(|r| (r.page, r.scale) == (page, key));
        if let Some(i) = known {
            let ready = self.ready.remove(i);
            self.ready.push(ready);
            return Some(());
        }
        let view = self.renderer.page(page, f64::from(scale)).ok()?;
        self.ready.push(Ready {
            page,
            scale: key,
            view,
            pictures: HashMap::new(),
        });
        let bytes = |ready: &Ready| -> usize {
            let shown = ready.pictures.values().flatten();
            let shown: usize = shown.map(|p| p.pixels.len() * 4).sum();
            let own: usize = ready.view.pictures.values().map(|p| p.size()).sum();
            shown + own
        };
        while self.ready.len() > MAX_PAGES
            || self.ready.len() > 1 && self.ready.iter().map(bytes).sum::<usize>() > MAX_PICTURES
        {
            self.ready.remove(0);
        }
        Some(())
    }

    /// Draws a page on a canvas, `scale` device pixels to a point across and
    /// down, its corner at `at`.
    pub fn draw_on(
        &mut self,
        page: usize,
        (across, down): (f32, f32),
        at: (f32, f32),
        canvas: &mut Canvas,
    ) {
        if self.prepare(page, across).is_none() {
            return;
        }
        let Some(ready) = self.ready.last_mut() else {
            return;
        };
        let mut sources = FromPage {
            renderer: &self.renderer,
            view: &ready.view,
            pictures: &mut ready.pictures,
        };
        let map = Affine([1.0, 0.0, 0.0, down / across, at.0, at.1]);
        let items = &ready.view.list.items;
        self.artist.draw(items, &map, canvas, &mut sources);
    }

    /// Draws a part of a page. A page that cannot be read stays white.
    pub fn draw(&mut self, page: usize, scale: f32, area: Area) -> Option<Drawn> {
        let mut canvas = Canvas::new(area, Color(0xffffffff));
        let mut complete = false;
        if self.prepare(page, scale).is_some()
            && let Some(ready) = self.ready.last_mut()
        {
            let mut sources = FromPage {
                renderer: &self.renderer,
                view: &ready.view,
                pictures: &mut ready.pictures,
            };
            let items = &ready.view.list.items;
            self.artist
                .draw(items, &Affine::IDENTITY, &mut canvas, &mut sources);
            complete = !ready.view.truncated;
        }
        Some(Drawn {
            bytes: canvas.pixels.len() * 4,
            image: canvas.image()?,
            complete,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_cut_without_gaps() {
        let grid = Grid::new(612.0, 792.0, 2.0);
        assert_eq!((grid.width, grid.height), (1224, 1584));
        assert_eq!((grid.columns(), grid.rows()), (2, 2));
        let last = grid.area(1, 1);
        assert_eq!(
            (last.left, last.width, last.top, last.height),
            (1024, 200, 1024, 560)
        );
        let sum: usize = (0..4)
            .map(|i| grid.area(i % 2, i / 2))
            .map(|a| a.width * a.height)
            .sum();
        assert_eq!(sum, 1224 * 1584);
        // Even an empty page has a pixel.
        assert_eq!(
            Grid::new(0.0, 1.0, 0.1),
            Grid {
                width: 1,
                height: 1
            }
        );
    }

    #[test]
    fn a_page_is_drawn_with_its_colours() {
        let content = "1 0 0 rg 0 0 50 100 re f 0 0 1 rg 50 0 50 50 re f";
        let file = format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
             2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R>>endobj\n\
             4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n\
             trailer<</Root 1 0 R>>\n",
            content.len()
        );
        let document = Document::open(file.into_bytes()).unwrap();
        let mut drawer = Drawer::new(Arc::new(document));
        let grid = Grid::new(100.0, 100.0, 1.0);
        let drawn = drawer.draw(0, 1.0, grid.area(0, 0)).unwrap();
        let bytes = drawn.image.as_bytes(0).unwrap();
        // Blue, green, red, alpha. Y grows upwards in the file.
        let at = |x: usize, y: usize| &bytes[(y * 100 + x) * 4..][..4];
        assert_eq!(at(10, 10), [0, 0, 255, 255]);
        assert_eq!(at(80, 10), [255, 255, 255, 255]);
        assert_eq!(at(80, 90), [255, 0, 0, 255]);
        // A page that is not there is white, not an error.
        let none = drawer.draw(7, 1.0, grid.area(0, 0)).unwrap();
        assert!(none.image.as_bytes(0).unwrap().iter().all(|b| *b == 255));
    }
}
