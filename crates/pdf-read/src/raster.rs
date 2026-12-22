//! Paints display items into pixels: for what a list cannot hold, such as
//! soft masks, and for whole pages without a screen.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use ed_render::{Blend, FontId, Item, Layer, PathCmd};

use crate::canvas::TOLERANCE;
use crate::document::Rect;
use crate::image::{Bitmap, Picture};
use crate::matrix::{IDENTITY, Matrix, Point, apply, invert, multiply};
use crate::path::{
    self, Cap, Join, Pen, Polygon, Seg, coverage, polygon_bounds, polygons, rect_path,
};

/// Most pixels that the layers of one picture may take together.
const MAX_LAYERS: usize = 32 << 20;
const MAX_DEPTH: usize = 64;

/// Pixels as red, green, blue and alpha from 0 to 1, the colours multiplied
/// by the alpha.
#[derive(Clone)]
pub struct Surface {
    /// Where the first pixel lies.
    x: i32,
    y: i32,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 4]>,
}

impl Surface {
    pub fn new(width: usize, height: usize, color: [f32; 4]) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
            pixels: vec![color; width * height],
        }
    }

    /// The same as bytes, with the colours not multiplied.
    pub fn bitmap(&self) -> Bitmap {
        let mut pixels = Vec::with_capacity(self.pixels.len() * 4);
        for &[r, g, b, a] in &self.pixels {
            let color = |v: f32| if a > 0.0 { byte(v / a) } else { 0 };
            pixels.extend([color(r), color(g), color(b), byte(a)]);
        }
        Bitmap {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// The colour at a point, mixed from the four pixels around it, as if
    /// the surface went on in all directions.
    pub fn wrapped(&self, x: f64, y: f64) -> [f32; 4] {
        let place = |v: f64, size: usize| {
            let v = (v - 0.5).rem_euclid(size as f64);
            let low = (v as usize).min(size - 1);
            (low, (low + 1) % size, (v - low as f64) as f32)
        };
        let (x0, x1, tx) = place(x, self.width);
        let (y0, y1, ty) = place(y, self.height);
        let at = |x: usize, y: usize| self.pixels[y * self.width + x];
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        [0, 1, 2, 3].map(|i| {
            let above = a[i] + (b[i] - a[i]) * tx;
            let below = c[i] + (d[i] - c[i]) * tx;
            above + (below - above) * ty
        })
    }

    /// The pixels that a box touches: the first ones and the size.
    fn window(&self, area: &Rect) -> Option<(usize, usize, usize, usize)> {
        let range = |low: f64, high: f64, start: i32, size: usize| {
            let start = f64::from(start);
            let from = (low - start).floor().clamp(0.0, size as f64) as usize;
            let to = (high - start).ceil().clamp(0.0, size as f64) as usize;
            (to > from).then_some((from, to - from))
        };
        let (x, width) = range(area.x0, area.x1, self.x, self.width)?;
        let (y, height) = range(area.y0, area.y1, self.y, self.height)?;
        Some((x, y, width, height))
    }

    /// Calls `visit` with each pixel inside the polygons, its middle and how
    /// much of it is covered.
    fn cover(&mut self, shape: &[Polygon], mut visit: impl FnMut(&mut [f32; 4], Point, f32)) {
        let mut area: Option<Rect> = None;
        for polygon in shape.iter().filter(|polygon| polygon.len() > 2) {
            let new = polygon_bounds(polygon);
            area = Some(area.map_or(new, |old| union(&old, &new)));
        }
        let Some((x0, y0, width, height)) = area.and_then(|area| self.window(&area)) else {
            return;
        };
        let (left, top) = (
            f64::from(self.x) + x0 as f64,
            f64::from(self.y) + y0 as f64,
        );
        let moved = shape.iter().map(|polygon| {
            let points = polygon.iter().map(|p| [p[0] - left, p[1] - top]);
            points.collect()
        });
        let covered = coverage(&moved.collect::<Vec<Polygon>>(), width, height);
        for (y, row) in covered.chunks_exact(width).enumerate() {
            let line = &mut self.pixels[(y0 + y) * self.width + x0..][..width];
            for (x, (pixel, &part)) in line.iter_mut().zip(row).enumerate() {
                if part > 0 {
                    let middle = [left + x as f64 + 0.5, top + y as f64 + 0.5];
                    visit(pixel, middle, f32::from(part) / 255.0);
                }
            }
        }
    }

    fn fill(&mut self, shape: &[Polygon], color: impl Fn(Point) -> [f32; 4]) {
        self.cover(shape, |pixel, at, part| {
            over(pixel, color(at).map(|v| v * part), Blend::Normal);
        });
    }
}

fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

pub fn union(a: &Rect, b: &Rect) -> Rect {
    Rect {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

fn premultiplied(color: ed_render::Color) -> [f32; 4] {
    let [r, g, b, a] = color.0.to_be_bytes().map(|v| f32::from(v) / 255.0);
    [r * a, g * a, b * a, a]
}

/// Puts a colour on top of another, both multiplied by their alpha.
fn over(below: &mut [f32; 4], above: [f32; 4], mode: Blend) {
    let (a, b) = (above[3], below[3]);
    if a <= 0.0 {
        return;
    }
    let mixed = if mode == Blend::Normal || b <= 0.0 {
        [above[0], above[1], above[2]]
    } else {
        let whole = |v: [f32; 4]| [0, 1, 2].map(|c| (v[c] / v[3]).clamp(0.0, 1.0));
        let mixed = blend(mode, whole(*below), whole(above));
        [0, 1, 2].map(|c| above[c] * (1.0 - b) + a * b * mixed[c])
    };
    for c in 0..3 {
        below[c] = mixed[c] + below[c] * (1.0 - a);
    }
    below[3] = a + b * (1.0 - a);
}

fn luminosity([r, g, b]: [f32; 3]) -> f32 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn saturation(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn with_luminosity(c: [f32; 3], wanted: f32) -> [f32; 3] {
    let by = wanted - luminosity(c);
    let c = c.map(|v| v + by);
    let light = luminosity(c);
    let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if low < 0.0 {
        c.map(|v| light + (v - light) * light / (light - low))
    } else if high > 1.0 {
        c.map(|v| light + (v - light) * (1.0 - light) / (high - light))
    } else {
        c
    }
}

fn with_saturation(c: [f32; 3], wanted: f32) -> [f32; 3] {
    let (low, range) = (c[0].min(c[1]).min(c[2]), saturation(c));
    if range <= 0.0 {
        return [0.0; 3];
    }
    c.map(|v| (v - low) / range * wanted)
}

/// The blend functions of PDF 32000-1, 11.3.5: `b` is below and `s` above.
fn blend(mode: Blend, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let hard = |b: f32, s: f32| {
        if s <= 0.5 {
            2.0 * b * s
        } else {
            1.0 - 2.0 * (1.0 - b) * (1.0 - s)
        }
    };
    let each = |f: &dyn Fn(f32, f32) -> f32| [0, 1, 2].map(|c| f(b[c], s[c]));
    match mode {
        Blend::Normal => s,
        Blend::Multiply => each(&|b, s| b * s),
        Blend::Screen => each(&|b, s| b + s - b * s),
        Blend::Overlay => each(&|b, s| hard(s, b)),
        Blend::Darken => each(&f32::min),
        Blend::Lighten => each(&f32::max),
        Blend::ColorDodge => each(&|b, s| {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }),
        Blend::ColorBurn => each(&|b, s| {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }),
        Blend::HardLight => each(&hard),
        Blend::SoftLight => each(&|b, s| {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 {
                    ((16.0 * b - 12.0) * b + 4.0) * b
                } else {
                    b.sqrt()
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }),
        Blend::Difference => each(&|b, s| (b - s).abs()),
        Blend::Exclusion => each(&|b, s| b + s - 2.0 * b * s),
        Blend::Hue => with_luminosity(with_saturation(s, saturation(b)), luminosity(b)),
        Blend::Saturation => with_luminosity(with_saturation(b, saturation(s)), luminosity(b)),
        Blend::Color => with_luminosity(s, luminosity(b)),
        Blend::Luminosity => with_luminosity(b, luminosity(s)),
    }
}

/// The outline of a glyph by font, glyph and size.
pub type Outlines<'a> = &'a dyn Fn(FontId, u32, f32) -> Vec<PathCmd>;

pub struct Painter<'a> {
    pictures: &'a BTreeMap<String, Picture>,
    outlines: Outlines<'a>,
    decoded: HashMap<String, Option<Rc<Bitmap>>>,
    /// Smaller copies by how much smaller they are.
    smaller: HashMap<(String, usize), Rc<Bitmap>>,
    layers_left: usize,
}

impl<'a> Painter<'a> {
    pub fn new(pictures: &'a BTreeMap<String, Picture>, outlines: Outlines<'a>) -> Self {
        Self {
            pictures,
            outlines,
            decoded: HashMap::new(),
            smaller: HashMap::new(),
            layers_left: MAX_LAYERS,
        }
    }

    /// Paints items; `map` takes them to the pixels of the surface.
    pub fn paint(&mut self, surface: &mut Surface, items: &[Item], map: Matrix) {
        self.items(surface, items, map, 0);
    }

    fn items(&mut self, surface: &mut Surface, items: &[Item], map: Matrix, depth: usize) {
        if depth < MAX_DEPTH {
            for item in items {
                self.item(surface, item, map, depth);
            }
        }
    }

    fn item(&mut self, surface: &mut Surface, item: &Item, map: Matrix, depth: usize) {
        match item {
            Item::Rect { rect, color } => {
                let color = premultiplied(*color);
                surface.fill(&[corners(rect, map)], |_| color);
            }
            Item::Line {
                from,
                to,
                width,
                color,
            } => {
                let line = [PathCmd::MoveTo(*from), PathCmd::LineTo(*to)];
                let color = premultiplied(*color);
                surface.fill(&stroked(&line, *width, map), |_| color);
            }
            Item::Path {
                cmds,
                color,
                stroke,
            } => {
                let shape = match stroke {
                    Some(width) => stroked(cmds, *width, map),
                    None => filled(cmds, map),
                };
                let color = premultiplied(*color);
                surface.fill(&shape, |_| color);
            }
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => {
                let color = premultiplied(*color);
                for glyph in glyphs {
                    let outline = (self.outlines)(glyph.font, glyph.id, *size);
                    let (x, y) = (origin.x + glyph.x, origin.y + glyph.y);
                    let place = [1.0, 0.0, 0.0, 1.0, f64::from(x), f64::from(y)];
                    surface.fill(&filled(&outline, multiply(place, map)), |_| color);
                }
            }
            Item::Image { rect, media } => self.picture(surface, media, rect, rect, map),
            Item::ClippedImage { clip, image, media } => {
                self.picture(surface, media, clip, image, map);
            }
            Item::Picture { media, map: place } => {
                let place = multiply(place.0.map(f64::from), map);
                let unit = ed_render::Rect::new(0.0, 0.0, 1.0, 1.0);
                self.sample(surface, media, &corners(&unit, place), place);
            }
            Item::Gradient { cmds, gradient } => {
                let Some(back) = invert(map) else { return };
                surface.fill(&filled(cmds, map), |[x, y]| {
                    let [x, y] = apply(back, x, y);
                    let place = gradient.place(ed_render::Point::new(x as f32, y as f32));
                    let color = place.and_then(|place| gradient.color(place));
                    color.map_or([0.0; 4], premultiplied)
                });
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let turn = ed_render::Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                let map = multiply(turn.0.map(f64::from), map);
                self.items(surface, items, map, depth + 1);
            }
            Item::Layer(layer) => self.layer(surface, layer, item.bounds(), map, depth),
        }
    }

    fn layer(
        &mut self,
        surface: &mut Surface,
        layer: &Layer,
        bounds: Option<ed_render::Rect>,
        map: Matrix,
        depth: usize,
    ) {
        let Some(area) = bounds.map(|bounds| polygon_bounds(&corners(&bounds, map))) else {
            return;
        };
        let Some((x, y, width, height)) = surface.window(&area) else {
            return;
        };
        let Some(left) = self.layers_left.checked_sub(width * height) else {
            // Better without the effect than not at all.
            return self.items(surface, &layer.items, map, depth + 1);
        };
        self.layers_left = left;
        let mut own = Surface::new(width, height, [0.0; 4]);
        (own.x, own.y) = (surface.x + x as i32, surface.y + y as i32);
        self.items(&mut own, &layer.items, map, depth + 1);
        let put = |x: usize, y: usize, below: &mut [f32; 4], part: f32| {
            let above = own.pixels[y * width + x].map(|v| v * part * layer.alpha);
            over(below, above, layer.blend);
        };
        if let Some(clip) = &layer.clip {
            let (left, top) = (f64::from(own.x), f64::from(own.y));
            surface.cover(&filled(clip, map), |below, at, part| {
                let (x, y) = (at[0] - left, at[1] - top);
                if x > 0.0 && y > 0.0 && (x as usize) < width && (y as usize) < height {
                    put(x as usize, y as usize, below, part);
                }
            });
        } else {
            for row in 0..height {
                let line = &mut surface.pixels[(y + row) * surface.width + x..][..width];
                for (column, below) in line.iter_mut().enumerate() {
                    put(column, row, below, 1.0);
                }
            }
        }
    }

    fn picture(
        &mut self,
        surface: &mut Surface,
        media: &str,
        clip: &ed_render::Rect,
        image: &ed_render::Rect,
        map: Matrix,
    ) {
        let place = [image.w, 0.0, 0.0, image.h, image.x, image.y].map(f64::from);
        self.sample(surface, media, &corners(clip, map), multiply(place, map));
    }

    /// Paints the picture that `place` puts from the unit square to the
    /// surface, as far as it lies in `shape`.
    fn sample(&mut self, surface: &mut Surface, media: &str, shape: &Polygon, place: Matrix) {
        let Some(back) = invert(place) else { return };
        let Some(bitmap) = self.bitmap(media) else {
            return;
        };
        let across = bitmap.width as f64 / place[0].hypot(place[1]);
        let down = bitmap.height as f64 / place[2].hypot(place[3]);
        let by = across.min(down).clamp(1.0, 4096.0) as usize;
        let bitmap = if by > 1 {
            let key = (media.to_owned(), by);
            let smaller = self.smaller.entry(key);
            smaller
                .or_insert_with(|| Rc::new(bitmap.shrink(by)))
                .clone()
        } else {
            bitmap
        };
        let size = (bitmap.width as f64, bitmap.height as f64);
        // The pixels of an enlarged picture keep their edges.
        let sharp = across.max(down) < 1.0;
        surface.fill(std::slice::from_ref(shape), |[x, y]| {
            let [u, v] = apply(back, x, y);
            let (mut u, mut v) = (u * size.0, v * size.1);
            if sharp {
                (u, v) = (u.floor() + 0.5, v.floor() + 0.5);
            }
            bitmap.at(u, v).map(|v| v / 255.0)
        });
    }

    fn bitmap(&mut self, media: &str) -> Option<Rc<Bitmap>> {
        if let Some(known) = self.decoded.get(media) {
            return known.clone();
        }
        let picture = self.pictures.get(media).and_then(Picture::decoded);
        let bitmap = picture.and_then(|picture| match picture {
            Picture::Rgba {
                width,
                height,
                pixels,
            } => Some(Rc::new(Bitmap {
                width: width as usize,
                height: height as usize,
                pixels: pixels.to_vec(),
            })),
            Picture::Jpeg(_) => None,
        });
        self.decoded.insert(media.to_owned(), bitmap.clone());
        bitmap
    }
}

fn corners(rect: &ed_render::Rect, map: Matrix) -> Polygon {
    let rect = Rect {
        x0: f64::from(rect.x),
        y0: f64::from(rect.y),
        x1: f64::from(rect.x + rect.w),
        y1: f64::from(rect.y + rect.h),
    };
    let corners = rect_path(&rect).into_iter().filter_map(|seg| match seg {
        Seg::Move([x, y]) | Seg::Line([x, y]) => Some(apply(map, x, y)),
        _ => None,
    });
    corners.collect()
}

fn segs(cmds: &[PathCmd], map: Matrix) -> Vec<Seg> {
    let p = |p: ed_render::Point| apply(map, f64::from(p.x), f64::from(p.y));
    let segs = cmds.iter().map(|cmd| match *cmd {
        PathCmd::MoveTo(a) => Seg::Move(p(a)),
        PathCmd::LineTo(a) => Seg::Line(p(a)),
        PathCmd::QuadTo(a, b) => Seg::Quad(p(a), p(b)),
        PathCmd::CubicTo(a, b, c) => Seg::Cubic(p(a), p(b), p(c)),
        PathCmd::Close => Seg::Close,
    });
    segs.collect()
}

fn filled(cmds: &[PathCmd], map: Matrix) -> Vec<Polygon> {
    polygons(&segs(cmds, map), TOLERANCE)
}

fn stroked(cmds: &[PathCmd], width: f32, map: Matrix) -> Vec<Polygon> {
    let pen = Pen {
        width: f64::from(width),
        cap: Cap::Butt,
        join: Join::Miter,
        miter_limit: 4.0,
    };
    let lines = path::flatten(&segs(cmds, IDENTITY), TOLERANCE);
    let mut outline = path::stroke(&lines, &pen, TOLERANCE);
    for p in outline.iter_mut().flatten() {
        *p = apply(map, p[0], p[1]);
    }
    outline
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values for backdrop 0.5, 0.25, 0.75 and source 0.25, 0.5, 1 worked
    /// out by hand from the formulas of the standard.
    #[test]
    fn blend_modes() {
        let (b, s) = ([0.5, 0.25, 0.75], [0.25, 0.5, 1.0]);
        for (mode, expected) in [
            (Blend::Normal, s),
            (Blend::Multiply, [0.125, 0.125, 0.75]),
            (Blend::Screen, [0.625, 0.625, 1.0]),
            (Blend::Overlay, [0.25, 0.25, 1.0]),
            (Blend::Darken, [0.25, 0.25, 0.75]),
            (Blend::Lighten, [0.5, 0.5, 1.0]),
            (Blend::ColorDodge, [2.0 / 3.0, 0.5, 1.0]),
            (Blend::ColorBurn, [0.0, 0.0, 0.75]),
            (Blend::HardLight, [0.25, 0.25, 1.0]),
            (Blend::SoftLight, [0.375, 0.25, 0.75f32.sqrt()]),
            (Blend::Difference, [0.25, 0.25, 0.25]),
            (Blend::Exclusion, [0.5, 0.5, 0.25]),
        ] {
            let got = blend(mode, b, s);
            let close = got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5);
            assert!(close, "{mode:?}: {got:?} is not {expected:?}");
        }
        // These keep the lightness of one of the two.
        for mode in [Blend::Hue, Blend::Saturation, Blend::Color] {
            let got = luminosity(blend(mode, b, s));
            assert!((got - luminosity(b)).abs() < 1e-5, "{mode:?}");
        }
        let got = luminosity(blend(Blend::Luminosity, b, s));
        assert!((got - luminosity(s)).abs() < 1e-5);
        // A grey takes on no colour from its hue.
        assert_eq!(blend(Blend::Color, b, [0.3; 3]), [luminosity(b); 3]);
    }

    #[test]
    fn layers_fade_as_a_whole() {
        let square = |x: f32| Item::Rect {
            rect: ed_render::Rect::new(x, 0.0, 4.0, 2.0),
            color: ed_render::Color(0x0000_00FF),
        };
        let items = [Item::Layer(Layer {
            alpha: 0.5,
            clip: Some(ed_render::rect_path(ed_render::Rect::new(
                1.0, 0.0, 9.0, 1.0,
            ))),
            items: vec![square(0.0), square(2.0)],
            ..Layer::default()
        })];
        let pictures = BTreeMap::new();
        let mut painter = Painter::new(&pictures, &|_, _, _| Vec::new());
        let mut surface = Surface::new(8, 2, [1.0; 4]);
        painter.paint(&mut surface, &items, IDENTITY);
        let row: Vec<f32> = surface.pixels.iter().map(|p| p[0]).collect();
        assert_eq!(row[..8], [1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 1.0, 1.0]);
        assert_eq!(row[8..], [1.0; 8]);
    }
}
