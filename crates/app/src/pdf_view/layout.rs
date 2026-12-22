//! Where the pages lie under each other, at any zoom. Positions are pixels
//! from the top of the first page's margin. Nothing here depends on the
//! number of pages but by a binary search.

use std::ops::Range;

use super::file::Placement;

/// Pixels of a point at 100 %.
pub const PX_PER_PT: f32 = 96.0 / 72.0;
/// Pixels of a point at a zoom, exact enough for thousands of pages.
pub fn px_per_pt(zoom: f32) -> f64 {
    f64::from(zoom) * 96.0 / 72.0
}

/// Between pages, and around them.
pub const GAP: f64 = 12.0;
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
/// What the zoom buttons step through.
const STEPS: [f32; 17] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0,
];

/// The next larger or smaller step from `zoom`.
pub fn step(zoom: f32, larger: bool) -> f32 {
    if larger {
        let next = STEPS.iter().find(|s| **s > zoom * 1.01);
        *next.unwrap_or(&MAX_ZOOM)
    } else {
        let next = STEPS.iter().rev().find(|s| **s < zoom * 0.99);
        *next.unwrap_or(&MIN_ZOOM)
    }
}

pub struct Column {
    sizes: Vec<(f32, f32)>,
    /// Heights of the pages before each, in points, and of all.
    before: Vec<f64>,
    widest: f32,
}

/// A place in the document that keeps its meaning when the zoom changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub page: usize,
    /// Points from the top left of the page.
    pub x: f32,
    pub y: f32,
}

impl Column {
    pub fn new(pages: &[Placement]) -> Self {
        let mut before = Vec::with_capacity(pages.len() + 1);
        let mut sum = 0.0;
        for page in pages {
            before.push(sum);
            sum += f64::from(page.height);
        }
        before.push(sum);
        Self {
            sizes: pages.iter().map(|p| (p.width, p.height)).collect(),
            before,
            widest: pages.iter().map(|p| p.width).fold(1.0, f32::max),
        }
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    /// Width and height of a page in points.
    pub fn size(&self, page: usize) -> (f32, f32) {
        self.sizes[page]
    }

    pub fn sizes(&self) -> &[(f32, f32)] {
        &self.sizes
    }

    pub fn top(&self, page: usize, zoom: f32) -> f64 {
        let s = px_per_pt(zoom);
        self.before[page.min(self.len())] * s + GAP * (page as f64 + 1.0)
    }

    pub fn height(&self, zoom: f32) -> f64 {
        self.top(self.len(), zoom)
    }

    pub fn width(&self, zoom: f32) -> f32 {
        self.widest * zoom * PX_PER_PT + 2.0 * GAP as f32
    }

    /// The left edge of a page in a view `width` wide, scrolled right by
    /// `scroll`.
    pub fn left(&self, page: usize, zoom: f32, width: f32, scroll: f32) -> f32 {
        let across = self.width(zoom).max(width);
        (across - self.sizes[page].0 * zoom * PX_PER_PT) / 2.0 - scroll
    }

    /// The page at a height; the one above in a gap, the first and last ones
    /// beyond the ends.
    pub fn page_at(&self, y: f64, zoom: f32) -> usize {
        let (mut low, mut high) = (0, self.len());
        while high - low > 1 {
            let middle = (low + high) / 2;
            if self.top(middle, zoom) <= y {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    }

    /// The pages that show between two heights.
    pub fn visible(&self, from: f64, to: f64, zoom: f32) -> Range<usize> {
        self.page_at(from, zoom)..(self.page_at(to, zoom) + 1).min(self.len())
    }

    /// The zoom at which the pages are as wide as the view, or page `page`
    /// shows whole in it.
    pub fn fit_width(&self, width: f32) -> f32 {
        let zoom = (width - 2.0 * GAP as f32) / (self.widest * PX_PER_PT);
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    }

    pub fn fit_page(&self, page: usize, width: f32, height: f32) -> f32 {
        let (w, h) = self.sizes[page];
        let room = |size: f32| size - 2.0 * GAP as f32;
        let zoom = (room(width) / (w * PX_PER_PT)).min(room(height) / (h * PX_PER_PT));
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(pages: usize) -> Column {
        // 300 x 600 points: 400 x 800 pixels.
        Column {
            sizes: vec![(300.0, 600.0); pages],
            before: (0..=pages).map(|i| i as f64 * 600.0).collect(),
            widest: 300.0,
        }
    }

    #[test]
    fn pages_lie_under_each_other_with_gaps() {
        let c = column(3);
        assert_eq!(c.top(0, 1.0), 12.0);
        assert_eq!(c.top(1, 1.0), 824.0);
        assert_eq!(c.height(1.0), 3.0 * 800.0 + 4.0 * 12.0);
        // The gaps do not grow with the zoom.
        assert_eq!(c.top(1, 2.0), 1624.0);
        assert_eq!(c.left(0, 1.0, 1000.0, 0.0), 300.0);
        assert_eq!(c.left(0, 4.0, 1000.0, 5.0), 7.0);
    }

    #[test]
    fn the_visible_pages_are_found() {
        let c = column(10_000);
        assert_eq!(c.visible(-50.0, 10.0, 1.0), 0..1);
        assert_eq!(c.visible(700.0, 830.0, 1.0), 0..2);
        let far = c.top(9_000, 1.0);
        assert_eq!(c.visible(far, far + 100.0, 1.0), 9_000..9_001);
        assert_eq!(c.visible(1e12, 2e12, 1.0), 9_999..10_000);
    }

    #[test]
    fn zoom_fits_and_steps() {
        let c = column(2);
        assert_eq!(c.fit_width(824.0), 2.0);
        assert_eq!(c.fit_page(1, 824.0, 424.0), 0.5);
        assert_eq!(c.fit_width(0.0), MIN_ZOOM);
        assert_eq!((step(1.0, true), step(1.0, false)), (1.1, 0.9));
        assert_eq!((step(0.83, true), step(0.83, false)), (0.9, 0.75));
        assert_eq!((step(16.0, true), step(0.1, false)), (16.0, 0.1));
    }
}
