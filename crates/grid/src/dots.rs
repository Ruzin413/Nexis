//! Edges and lines on whole pixels of the screen, which at 125% or 150% are
//! smaller than the pixels sizes are given in.

/// How many pixels of the screen there are to one of a size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dots {
    pub scale: f32,
}

impl Default for Dots {
    fn default() -> Self {
        Dots { scale: 1.0 }
    }
}

impl Dots {
    /// The edge of the screen's pixels next to `v`, both counted from
    /// `origin` in the window.
    pub fn edge(self, origin: f32, v: f32) -> f32 {
        ((origin + v) * self.scale).round() / self.scale - origin
    }

    /// A line `v` thick with all of its pixels full, one at least.
    pub fn line(self, v: f32) -> f32 {
        // 2 at 150% is 3 even when the product falls a little short.
        (v * self.scale + 0.01).floor().max(1.0) / self.scale
    }

    /// The thinnest line there is.
    pub fn hair(self) -> f32 {
        1.0 / self.scale
    }

    /// Lines one after the other from `at` on: where each begins, and its
    /// size, which is a pixel more or less so that none is blurred.
    pub fn between(self, origin: f32, at: f32, size: f32) -> (f32, f32) {
        let start = self.edge(origin, at);
        (start, self.edge(origin, at + size) - start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixels of the screen from the first to behind the last that a
    /// strip fills, as GPUI rounds them.
    fn pixels(dots: Dots, origin: f32, v: f32, size: f32) -> (i32, i32) {
        let on = |v: f32| ((origin + v) * dots.scale).round() as i32;
        (on(v), on(v + size))
    }

    #[test]
    fn every_grid_line_is_one_pixel_and_the_cells_have_no_gaps() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            let dots = Dots { scale };
            for zoom in [0.25, 0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.33, 2.0, 4.0] {
                for origin in [0.0, 0.4, 163.2, 211.7] {
                    let mut at = 35.3;
                    let mut end = pixels(dots, origin, dots.edge(origin, at), 0.0).0;
                    for size in (0..400).map(|i| (20.0 + (i * 37 % 91) as f32) * zoom) {
                        let (x, w) = dots.between(origin, at, size);
                        let (from, to) = pixels(dots, origin, x, w);
                        assert_eq!(from, end, "{scale} {zoom} {origin} {at}");
                        // The size is right to one pixel.
                        assert!(((to - from) as f32 - size * scale).abs() <= 1.01);
                        let hair = dots.hair();
                        let line = pixels(dots, origin, x + w - hair, hair);
                        assert_eq!(line, (to - 1, to), "{scale} {zoom} {origin} {at}");
                        (at, end) = (at + size, to);
                    }
                }
            }
        }
    }

    #[test]
    fn thick_lines_keep_their_order() {
        let at = |scale| {
            let dots = Dots { scale };
            [1.0, 2.0, 3.0].map(|v| (dots.line(v) * scale).round() as i32)
        };
        assert_eq!(at(1.0), [1, 2, 3]);
        assert_eq!(at(1.25), [1, 2, 3]);
        assert_eq!(at(1.5), [1, 3, 4]);
        assert_eq!(at(2.0), [2, 4, 6]);
        assert_eq!(at(0.5), [1, 1, 1]);
    }
}
