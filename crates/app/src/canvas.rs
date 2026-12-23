//! Draws display lists into memory, away from the window's thread: whole PDF
//! pages, and the items GPUI has no way to paint (gradients, turned pictures
//! and layers).
//!
//! Edges are smoothed by the exact area they cover. Rectangles and thin lines
//! snap to whole pixels, so that table lines are sharp and coloured cells
//! meet without a gap.

use std::collections::HashMap;
use std::sync::Arc;

use ed_render::{Affine, Blend, Color, FontId, Gradient, Item, Layer, PathCmd, Point, Rect};
use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};

use crate::raster::{self, Mask, Polyline};

/// How deep layers and turns may lie in one another.
const MAX_DEPTH: usize = 32;
/// Glyph positions are kept to a quarter of a pixel.
const PHASES: f32 = 4.0;
/// Glyphs larger than this are filled each time instead of kept.
const MAX_GLYPH: f32 = 200.0;
/// Bytes of glyph masks kept.
const MAX_MASKS: usize = 16 << 20;
/// A corner reaches out this many times half the line's width at most.
const MITER_LIMIT: f32 = 4.0;

/// Red, green, blue and alpha of a picture, not multiplied by the alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<Vec<[u8; 4]>>,
}

/// Where a canvas gets what a display list only names.
pub trait Sources {
    /// The picture under `media`, to be shown `width` by `height` pixels
    /// large. It may be given smaller than it is, but not smaller than that.
    fn picture(&mut self, media: &str, width: f32, height: f32) -> Option<Picture>;
    fn outline(&mut self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd>;
}

/// A part of the device's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
}

impl Area {
    /// The whole pixels that `r` touches.
    pub fn around(r: Rect) -> Area {
        let far = |v: f32| v.clamp(-1e7, 1e7);
        let (left, top) = (far(r.x).floor() as i32, far(r.y).floor() as i32);
        Area {
            left,
            top,
            width: (far(r.x + r.w).ceil() as i32 - left).max(0) as usize,
            height: (far(r.y + r.h).ceil() as i32 - top).max(0) as usize,
        }
    }

    fn right(&self) -> i32 {
        self.left + self.width as i32
    }

    fn bottom(&self) -> i32 {
        self.top + self.height as i32
    }

    pub fn overlap(&self, other: &Area) -> Option<Area> {
        let (left, top) = (self.left.max(other.left), self.top.max(other.top));
        let width = self.right().min(other.right()) - left;
        let height = self.bottom().min(other.bottom()) - top;
        (width > 0 && height > 0).then_some(Area {
            left,
            top,
            width: width as usize,
            height: height as usize,
        })
    }
}

/// Pixels with their colours multiplied by the alpha.
pub struct Canvas {
    pub area: Area,
    pub pixels: Vec<[u8; 4]>,
}

fn over(below: &mut [u8; 4], color: [u8; 4], coverage: u8) {
    if coverage == 255 && color[3] == 255 {
        *below = color;
        return;
    }
    let part = |v: u8| (u32::from(v) * u32::from(coverage) + 127) / 255;
    let rest = 255 - part(color[3]);
    for i in 0..4 {
        below[i] = (part(color[i]) + (u32::from(below[i]) * rest + 127) / 255).min(255) as u8;
    }
}

/// The bytes of a colour, multiplied by its alpha.
fn premultiplied(color: Color) -> [u8; 4] {
    let [r, g, b, a] = color.0.to_be_bytes();
    let part = |v: u8| ((u32::from(v) * u32::from(a) + 127) / 255) as u8;
    [part(r), part(g), part(b), a]
}

impl Canvas {
    pub fn new(area: Area, color: Color) -> Canvas {
        Canvas {
            area,
            pixels: vec![premultiplied(color); area.width * area.height],
        }
    }

    /// The part of a row from `left` to `right`, in device pixels.
    fn row(&mut self, y: i32, left: i32, right: i32) -> &mut [[u8; 4]] {
        let start = (y - self.area.top) as usize * self.area.width;
        let at = |x: i32| start + (x - self.area.left) as usize;
        &mut self.pixels[at(left)..at(right)]
    }

    fn fill_area(&mut self, area: Area, color: [u8; 4]) {
        let Some(area) = area.overlap(&self.area) else {
            return;
        };
        for y in area.top..area.bottom() {
            let row = self.row(y, area.left, area.right());
            if color[3] == 255 {
                row.fill(color);
            } else {
                row.iter_mut().for_each(|p| over(p, color, 255));
            }
        }
    }

    fn blit(&mut self, mask: &Mask, x: i32, y: i32, color: [u8; 4]) {
        let area = Area {
            left: x + mask.left,
            top: y + mask.top,
            width: mask.width as usize,
            height: mask.height as usize,
        };
        let Some(seen) = area.overlap(&self.area) else {
            return;
        };
        for y in seen.top..seen.bottom() {
            let start = (y - area.top) as usize * area.width + (seen.left - area.left) as usize;
            let alpha = &mask.alpha[start..start + seen.width];
            let row = self.row(y, seen.left, seen.right());
            for (p, a) in row.iter_mut().zip(alpha) {
                if *a > 0 {
                    over(p, color, *a);
                }
            }
        }
    }

    /// Paints `top` over this canvas as a whole.
    fn compose(&mut self, top: &Canvas, alpha: f32, blend: Blend) {
        let Some(area) = top.area.overlap(&self.area) else {
            return;
        };
        let strength = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        for y in area.top..area.bottom() {
            let start =
                (y - top.area.top) as usize * top.area.width + (area.left - top.area.left) as usize;
            let source = &top.pixels[start..start + area.width];
            let row = self.row(y, area.left, area.right());
            for (below, s) in row.iter_mut().zip(source) {
                if s[3] == 0 {
                    continue;
                }
                if blend == Blend::Normal {
                    over(below, *s, strength);
                } else {
                    *below = blended(*below, *s, alpha.clamp(0.0, 1.0), blend);
                }
            }
        }
    }

    /// Paints another canvas over this one, where they overlap.
    pub fn paint(&mut self, top: &Canvas) {
        self.compose(top, 1.0, Blend::Normal);
    }

    /// The pixels as GPUI shows them.
    pub fn image(&self) -> Option<Arc<RenderImage>> {
        let header = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            self.area.width, self.area.height
        );
        let mut bytes = Vec::with_capacity(header.len() + self.pixels.len() * 4);
        bytes.extend_from_slice(header.as_bytes());
        let opaque = self.pixels.iter().all(|p| p[3] == 255);
        if opaque {
            bytes.extend_from_slice(self.pixels.as_flattened());
        } else {
            bytes.extend_from_slice(self.straight().as_flattened());
        }
        decode(ImageFormat::Pnm, bytes)
    }

    /// The pixels, their colors not multiplied by the alpha.
    pub fn straight(&self) -> Vec<[u8; 4]> {
        let one = |p: &[u8; 4]| {
            let a = u32::from(p[3]).max(1);
            let full = |v: u8| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8;
            [full(p[0]), full(p[1]), full(p[2]), p[3]]
        };
        self.pixels.iter().map(one).collect()
    }
}

/// Reads an encoded picture. Works on any thread.
fn decode(format: ImageFormat, bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    // Only SVG pictures use the renderer.
    Image::from_bytes(format, bytes)
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .ok()
}

impl Picture {
    pub fn from_image(image: &RenderImage) -> Option<Picture> {
        let size = image.size(0);
        let (bgra, _) = image.as_bytes(0)?.as_chunks::<4>();
        Some(Picture {
            width: size.width.0.max(0) as usize,
            height: size.height.0.max(0) as usize,
            pixels: Arc::new(bgra.iter().map(|&[b, g, r, a]| [r, g, b, a]).collect()),
        })
    }

    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
        let (pixels, _) = rgba.as_chunks::<4>();
        let (width, height) = (width as usize, height as usize);
        (width > 0 && width.checked_mul(height)? == pixels.len()).then(|| Picture {
            width,
            height,
            pixels: Arc::new(pixels.to_vec()),
        })
    }

    /// The picture with at most as many pixels as it is shown with, each the
    /// mean of those it stands for.
    pub fn reduced(&self, width: f32, height: f32) -> Picture {
        let fit = |have: usize, want: f32| (want.ceil().max(1.0) as usize).min(have.max(1));
        let (w, h) = (fit(self.width, width), fit(self.height, height));
        if (w, h) == (self.width, self.height) {
            return self.clone();
        }
        let columns: Vec<u32> = (0..self.width)
            .map(|x| (x * w / self.width) as u32)
            .collect();
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            // Never empty, for the result is not larger.
            let rows = (y * self.height).div_ceil(h)..((y + 1) * self.height).div_ceil(h);
            let mut sums = vec![[0u64; 5]; w];
            for row in rows {
                let row = &self.pixels[row * self.width..(row + 1) * self.width];
                for (p, &column) in row.iter().zip(&columns) {
                    let sum = &mut sums[column as usize];
                    let a = u64::from(p[3]);
                    sum[0] += u64::from(p[0]) * a;
                    sum[1] += u64::from(p[1]) * a;
                    sum[2] += u64::from(p[2]) * a;
                    sum[3] += a;
                    sum[4] += 1;
                }
            }
            pixels.extend(sums.iter().map(|s| {
                let alpha = s[3].max(1);
                let color = |v: u64| ((v + alpha / 2) / alpha) as u8;
                let a = (s[3] + s[4] / 2) / s[4].max(1);
                [color(s[0]), color(s[1]), color(s[2]), a as u8]
            }));
        }
        Picture {
            width: w,
            height: h,
            pixels: Arc::new(pixels),
        }
    }

    /// The colour at a place in pixels, mixed from the four around it and
    /// multiplied by the alpha.
    fn sample(&self, x: f32, y: f32) -> [u8; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (((x - left) * 256.0) as u32, ((y - top) * 256.0) as u32);
        let column = |v: f32| (v.max(0.0) as usize).min(self.width - 1);
        let row = |v: f32| (v.max(0.0) as usize).min(self.height - 1) * self.width;
        let (x0, y0) = (column(left), row(top));
        if fx < 3 && fy < 3 {
            return premultiplied_pixel(self.pixels[y0 + x0]);
        }
        let (x1, y1) = (column(left + 1.0), row(top + 1.0));
        let corners = [
            (
                premultiplied_pixel(self.pixels[y0 + x0]),
                (256 - fx) * (256 - fy),
            ),
            (premultiplied_pixel(self.pixels[y0 + x1]), fx * (256 - fy)),
            (premultiplied_pixel(self.pixels[y1 + x0]), (256 - fx) * fy),
            (premultiplied_pixel(self.pixels[y1 + x1]), fx * fy),
        ];
        let mut out = [0; 4];
        for (i, out) in out.iter_mut().enumerate() {
            let sum: u32 = corners.iter().map(|(c, w)| u32::from(c[i]) * w).sum();
            *out = ((sum + 32768) >> 16) as u8;
        }
        out
    }
}

fn premultiplied_pixel(p: [u8; 4]) -> [u8; 4] {
    if p[3] == 255 {
        return p;
    }
    let part = |v: u8| ((u32::from(v) * u32::from(p[3]) + 127) / 255) as u8;
    [part(p[0]), part(p[1]), part(p[2]), p[3]]
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MaskKey {
    font: FontId,
    glyph: u32,
    size: u32,
    phase: u8,
}

/// Draws display lists. Keeps glyphs, so one should serve a document.
#[derive(Default)]
pub struct Artist {
    /// `None` for glyphs with nothing to paint, such as spaces.
    masks: HashMap<MaskKey, Option<Arc<Mask>>>,
    mask_bytes: usize,
    /// Signed areas of the shape being filled.
    cells: Vec<f32>,
    alphas: Vec<u8>,
}

/// The scale of a map that only scales, evenly, and moves.
fn plain_scale(map: &Affine) -> Option<f32> {
    let [a, b, c, d, ..] = map.0;
    (b == 0.0 && c == 0.0 && a == d && a > 0.0).then_some(a)
}

fn scale_of(map: &Affine) -> f32 {
    let [a, b, c, d, ..] = map.0;
    (a * d - b * c).abs().sqrt()
}

/// The device box of a rectangle, if the map keeps it upright.
fn upright(rect: Rect, map: &Affine) -> Option<Rect> {
    let [a, b, c, d, ..] = map.0;
    let small = (a.abs() + b.abs() + c.abs() + d.abs()) * 1e-5;
    if !(b.abs() <= small && c.abs() <= small || a.abs() <= small && d.abs() <= small) {
        return None;
    }
    let p = map.apply(Point::new(rect.x, rect.y));
    let q = map.apply(Point::new(rect.x + rect.w, rect.y + rect.h));
    let (x, y) = (p.x.min(q.x), p.y.min(q.y));
    Some(Rect::new(x, y, (p.x - q.x).abs(), (p.y - q.y).abs()))
}

/// The whole pixels an upright box is drawn on: at least one each way.
fn snapped(r: Rect) -> Area {
    let side = |from: f32, size: f32, across: f32| {
        let (from, size) = (from.clamp(-1e7, 1e7), size.clamp(0.0, 2e7));
        // Cells that meet must share an edge; a rule keeps its width wherever
        // it lies.
        if size < 1.0 || size < 1.5 && across > size * 8.0 {
            return ((from + size / 2.0 - 0.5).round() as i32, 1);
        }
        let start = from.round() as i32;
        (
            start,
            ((from + size).round() as i32 - start).max(1) as usize,
        )
    };
    let ((left, width), (top, height)) = (side(r.x, r.w, r.h), side(r.y, r.h, r.w));
    Area {
        left,
        top,
        width,
        height,
    }
}

impl Artist {
    /// Draws items, placed by `map`, on the canvas.
    pub fn draw(
        &mut self,
        items: &[Item],
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
    ) {
        self.items(items, map, canvas, sources, 0);
    }

    fn items(
        &mut self,
        items: &[Item],
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for item in items {
            self.item(item, map, canvas, sources, depth);
        }
    }

    fn item(
        &mut self,
        item: &Item,
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
        depth: usize,
    ) {
        match item {
            Item::Rect { rect, color } => self.rect(*rect, *color, map, canvas),
            Item::Line {
                from,
                to,
                width,
                color,
            } => {
                if let Some(r) = crate::paint::axis_line_rect(*from, *to, *width) {
                    self.rect(r, *color, map, canvas);
                } else {
                    let cmds = [PathCmd::MoveTo(*from), PathCmd::LineTo(*to)];
                    self.path(&cmds, Some(*width), *color, map, canvas);
                }
            }
            Item::Path {
                cmds,
                color,
                stroke,
            } => self.path(cmds, *stroke, *color, map, canvas),
            Item::Gradient { cmds, gradient } => self.gradient(cmds, gradient, map, canvas),
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => {
                let ink = premultiplied(*color);
                for g in glyphs {
                    let at = Point::new(origin.x + g.x, origin.y + g.y);
                    self.glyph(g.font, g.id, *size, at, ink, map, canvas, sources);
                }
            }
            Item::Image { rect, media } => {
                self.picture(media, &square_on(*rect), None, map, canvas, sources);
            }
            Item::ClippedImage { clip, image, media } => {
                let clip = Some(*clip);
                self.picture(media, &square_on(*image), clip, map, canvas, sources);
            }
            Item::Picture { media, map: placed } => {
                self.picture(media, placed, None, map, canvas, sources)
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                self.items(items, &map.then(&turn), canvas, sources, depth + 1);
            }
            Item::Layer(layer) => self.layer(layer, map, canvas, sources, depth),
        }
    }

    fn layer(
        &mut self,
        layer: &Layer,
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
        depth: usize,
    ) {
        if layer.clip.is_none() && layer.alpha >= 1.0 && layer.blend == Blend::Normal {
            return self.items(&layer.items, map, canvas, sources, depth + 1);
        }
        let mut area = Some(canvas.area);
        if let Some(clip) = &layer.clip {
            let bounds = path_area(clip, map);
            area = bounds.and_then(|bounds| bounds.overlap(&canvas.area));
        }
        let Some(area) = area.filter(|_| layer.alpha > 0.0) else {
            return;
        };
        let mut top = Canvas::new(area, Color(0));
        self.items(&layer.items, map, &mut top, sources, depth + 1);
        if let Some(clip) = &layer.clip {
            let lines = raster::polylines(clip.iter().map(|c| c.map(|p| map.apply(p))));
            let mut cut = Canvas::new(area, Color(0));
            self.fill(&lines, area, |y, left, alphas| {
                let row = cut.row(y, left, left + alphas.len() as i32);
                let start = (y - area.top) as usize * area.width + (left - area.left) as usize;
                let source = &top.pixels[start..start + alphas.len()];
                for ((p, s), a) in row.iter_mut().zip(source).zip(alphas) {
                    over(p, *s, *a);
                }
            });
            top = cut;
        }
        canvas.compose(&top, layer.alpha, layer.blend);
    }

    fn rect(&mut self, rect: Rect, color: Color, map: &Affine, canvas: &mut Canvas) {
        match upright(rect, map) {
            Some(r) => canvas.fill_area(snapped(r), premultiplied(color)),
            None => self.path(&ed_render::rect_path(rect), None, color, map, canvas),
        }
    }

    fn path(
        &mut self,
        cmds: &[PathCmd],
        stroke: Option<f32>,
        color: Color,
        map: &Affine,
        canvas: &mut Canvas,
    ) {
        let mut lines = raster::polylines(cmds.iter().map(|c| c.map(|p| map.apply(p))));
        if let Some(width) = stroke {
            // The thinnest line that shows everywhere is one pixel wide.
            lines = outlined(&lines, (width * scale_of(map)).max(1.0));
        }
        let ink = premultiplied(color);
        self.fill(&lines, canvas.area, |y, left, alphas| {
            let row = canvas.row(y, left, left + alphas.len() as i32);
            for (p, a) in row.iter_mut().zip(alphas) {
                if *a > 0 {
                    over(p, ink, *a);
                }
            }
        });
    }

    fn gradient(
        &mut self,
        cmds: &[PathCmd],
        gradient: &Gradient,
        map: &Affine,
        canvas: &mut Canvas,
    ) {
        let Some(back) = map.invert() else { return };
        // Colours in steps finer than the eye sees; the sums are done once.
        const STEPS: usize = 1024;
        let colors: Vec<[u8; 4]> = (0..=STEPS)
            .map(|i| {
                let color = gradient.color(i as f32 / STEPS as f32);
                premultiplied(color.unwrap_or(Color(0)))
            })
            .collect();
        let lines = raster::polylines(cmds.iter().map(|c| c.map(|p| map.apply(p))));
        self.fill(&lines, canvas.area, |y, left, alphas| {
            let row = canvas.row(y, left, left + alphas.len() as i32);
            for (x, (p, a)) in row.iter_mut().zip(alphas).enumerate() {
                let at = Point::new((left + x as i32) as f32 + 0.5, y as f32 + 0.5);
                if *a > 0
                    && let Some(place) = gradient.place(back.apply(at))
                {
                    over(p, colors[(place * STEPS as f32) as usize], *a);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &mut self,
        font: FontId,
        glyph: u32,
        size: f32,
        at: Point,
        ink: [u8; 4],
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
    ) {
        let place = map.apply(at);
        let big = size * scale_of(map);
        let reach = big * 2.0;
        let area = canvas.area;
        if !(place.x.is_finite() && place.y.is_finite() && big > 0.0)
            || place.x + reach * 2.0 < area.left as f32
            || place.x - reach > area.right() as f32
            || place.y + reach < area.top as f32
            || place.y - reach > area.bottom() as f32
        {
            return;
        }
        let (Some(scale), true) = (plain_scale(map), big <= MAX_GLYPH) else {
            let outline = sources.outline(font, glyph, size);
            let placed = |p: Point| map.apply(Point::new(p.x + at.x, p.y + at.y));
            let lines = raster::polylines(outline.into_iter().map(|c| c.map(placed)));
            return self.fill(&lines, canvas.area, |y, left, alphas| {
                let row = canvas.row(y, left, left + alphas.len() as i32);
                row.iter_mut()
                    .zip(alphas)
                    .for_each(|(p, a)| over(p, ink, *a));
            });
        };
        let steps = (place.x * PHASES).round() as i32;
        let key = MaskKey {
            font,
            glyph,
            size: (size * scale).to_bits(),
            phase: steps.rem_euclid(PHASES as i32) as u8,
        };
        if self.mask_bytes > MAX_MASKS {
            self.masks.clear();
            self.mask_bytes = 0;
        }
        let bytes = &mut self.mask_bytes;
        let mask = self.masks.entry(key).or_insert_with(|| {
            let outline = sources.outline(font, glyph, size * scale);
            let mask = raster::rasterize(&outline, f32::from(key.phase) / PHASES, 0.0);
            *bytes += 64 + mask.as_ref().map_or(0, |m| m.alpha.len());
            mask.map(Arc::new)
        });
        if let Some(mask) = mask {
            let x = steps.div_euclid(PHASES as i32);
            canvas.blit(mask, x, place.y.round() as i32, ink);
        }
    }

    /// Draws a picture whose unit square is placed by `placed` and `map`,
    /// inside `clip`.
    fn picture(
        &mut self,
        media: &str,
        placed: &Affine,
        clip: Option<Rect>,
        map: &Affine,
        canvas: &mut Canvas,
        sources: &mut dyn Sources,
    ) {
        const UNIT: Rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let mut whole = map.then(placed);
        let straight = upright(UNIT, &whole);
        let frame = straight.map(snapped);
        // The picture itself lies on whole pixels too, so that the strips
        // some programs cut pictures into meet.
        if let (Some(r), Some(f)) = (straight, frame)
            && r.w > 0.0
            && r.h > 0.0
        {
            let (sx, sy) = (f.width as f32 / r.w, f.height as f32 / r.h);
            let snap = Affine([
                sx,
                0.0,
                0.0,
                sy,
                f.left as f32 - r.x * sx,
                f.top as f32 - r.y * sy,
            ]);
            whole = snap.then(&whole);
        }
        let Some(back) = whole.invert() else { return };
        let mut area = frame
            .or_else(|| path_area(&ed_render::rect_path(UNIT), &whole))
            .and_then(|area| area.overlap(&canvas.area));
        let mut turned_clip = false;
        if let (Some(clip), Some(seen)) = (clip, area) {
            area = match upright(clip, map) {
                Some(r) => snapped(r).overlap(&seen),
                None => {
                    turned_clip = true;
                    Some(seen)
                }
            };
        }
        let Some(area) = area else { return };
        let [a, b, c, d, ..] = whole.0;
        let Some(picture) = sources.picture(media, a.hypot(b), c.hypot(d)) else {
            return;
        };
        if picture.pixels.is_empty() {
            return;
        }
        let (w, h) = (picture.width as f32, picture.height as f32);
        let back = Affine([w, 0.0, 0.0, h, 0.0, 0.0]).then(&back);
        let step = (back.0[0], back.0[1]);
        let mut paint = |y: i32, left: i32, alphas: Option<&[u8]>, count: usize| {
            let mut at = back.apply(Point::new(left as f32 + 0.5, y as f32 + 0.5));
            let row = canvas.row(y, left, left + count as i32);
            for (x, p) in row.iter_mut().enumerate() {
                let coverage = alphas.map_or(255, |a| a[x]);
                if coverage > 0 {
                    over(p, picture.sample(at.x, at.y), coverage);
                }
                at.x += step.0;
                at.y += step.1;
            }
        };
        if frame.is_some() && !turned_clip {
            for y in area.top..area.bottom() {
                paint(y, area.left, None, area.width);
            }
            return;
        }
        // Turned: the edges are smoothed. A clip has the same map, so it is
        // turned the same way; then it lies inside the picture as a rule.
        let (shape, to) = match clip.filter(|_| turned_clip) {
            Some(clip) => (clip, map),
            None => (UNIT, &whole),
        };
        let shape = ed_render::rect_path(shape).into_iter();
        let edge = raster::polylines(shape.map(|c| c.map(|p| to.apply(p))));
        self.fill(&edge, area, |y, left, alphas| {
            paint(y, left, Some(alphas), alphas.len());
        });
    }

    /// Fills closed outlines given in device pixels, and hands out the
    /// coverage of each row that has any: the row, its first pixel and the
    /// alphas.
    fn fill(&mut self, lines: &[Polyline], area: Area, mut paint: impl FnMut(i32, i32, &[u8])) {
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in lines.iter().flat_map(|line| &line.points) {
            if !(p.x.is_finite() && p.y.is_finite()) {
                return;
            }
            low = [low[0].min(p.x), low[1].min(p.y)];
            high = [high[0].max(p.x), high[1].max(p.y)];
        }
        if low[0] > high[0] {
            return;
        }
        let around = Rect::new(low[0], low[1], high[0] - low[0], high[1] - low[1]);
        let Some(area) = Area::around(around).overlap(&area) else {
            return;
        };
        let stride = area.width + 2;
        self.cells.clear();
        self.cells.resize(stride * area.height, 0.0);
        let to = |p: Point| Point::new(p.x - area.left as f32, p.y - area.top as f32);
        for line in lines {
            let points = &line.points;
            for pair in points.windows(2) {
                edge(&mut self.cells, area, to(pair[0]), to(pair[1]));
            }
            if let (Some(&first), Some(&last)) = (points.first(), points.last())
                && first != last
            {
                edge(&mut self.cells, area, to(last), to(first));
            }
        }
        self.alphas.resize(area.width, 0);
        for (y, row) in self.cells.chunks_exact(stride).enumerate() {
            let mut sum = 0.0f32;
            let (mut first, mut end) = (area.width, 0);
            for (x, (cell, alpha)) in row.iter().zip(&mut self.alphas).enumerate() {
                sum += cell;
                *alpha = (sum.abs().min(1.0) * 255.0 + 0.5) as u8;
                if *alpha > 0 {
                    first = first.min(x);
                    end = x + 1;
                }
            }
            if first < end {
                let (y, x) = (area.top + y as i32, area.left + first as i32);
                paint(y, x, &self.alphas[first..end]);
            }
        }
    }
}

/// The map that puts the unit square on `r`.
fn square_on(r: Rect) -> Affine {
    Affine([r.w, 0.0, 0.0, r.h, r.x, r.y])
}

fn path_area(cmds: &[PathCmd], map: &Affine) -> Option<Area> {
    let placed: Vec<PathCmd> = cmds.iter().map(|c| c.map(|p| map.apply(p))).collect();
    ed_render::path_bounds(&placed).map(Area::around)
}

/// Adds one edge of a shape, cut to the area. What lies left of it still
/// counts for the pixels to its right.
fn edge(cells: &mut [f32], area: Area, mut a: Point, mut b: Point) {
    let (w, h) = (area.width as f32, area.height as f32);
    if a.y == b.y || a.y.max(b.y) <= 0.0 || a.y.min(b.y) >= h || a.x.min(b.x) >= w {
        return;
    }
    let slope = (b.x - a.x) / (b.y - a.y);
    let cut = |p: Point, a: Point| {
        let y = p.y.clamp(0.0, h);
        if y == p.y {
            p
        } else {
            Point::new(a.x + (y - a.y) * slope, y)
        }
    };
    (a, b) = (cut(a, a), cut(b, a));
    let mut add = |p: Point, q: Point| {
        if p.x.min(q.x) < w {
            let inside = |p: Point| Point::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h));
            raster::add_line(cells, area.width + 2, area.height, inside(p), inside(q));
        }
    };
    // Split where the edge crosses the left and the right side.
    let mut from = a;
    let mut sides = [0.0, w];
    if b.x < a.x {
        sides.reverse();
    }
    for side in sides {
        if (from.x - side) * (b.x - side) < 0.0 {
            let y = a.y + (side - a.x) * (b.y - a.y) / (b.x - a.x);
            let at = Point::new(side, y.clamp(a.y.min(b.y), a.y.max(b.y)));
            add(from, at);
            from = at;
        }
    }
    add(from, b);
}

/// The outline of lines drawn `width` wide, with flat ends and pointed
/// corners. All pieces run the same way round, so they add up.
fn outlined(lines: &[Polyline], width: f32) -> Vec<Polyline> {
    let r = width / 2.0;
    let mut out = Vec::new();
    let mut piece = |points: &[Point]| {
        let next = points.iter().cycle().skip(1);
        let area: f32 = points
            .iter()
            .zip(next)
            .map(|(p, q)| p.x * q.y - q.x * p.y)
            .sum();
        let mut points = points.to_vec();
        if area < 0.0 {
            points.reverse();
        }
        out.push(Polyline {
            points,
            closed: true,
        });
    };
    for line in lines {
        let mut points = line.points.clone();
        points.dedup();
        if line.closed && points.len() > 2 && points.first() == points.last() {
            points.pop();
        }
        let count = points.len();
        if count < 2 {
            continue;
        }
        let pieces = if line.closed && count > 2 {
            count
        } else {
            count - 1
        };
        let side = |i: usize| {
            let (a, b) = (points[i % count], points[(i + 1) % count]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.hypot(dy);
            Point::new(-dy / length * r, dx / length * r)
        };
        for i in 0..pieces {
            let (a, b, n) = (points[i], points[(i + 1) % count], side(i));
            piece(&[
                Point::new(a.x + n.x, a.y + n.y),
                Point::new(b.x + n.x, b.y + n.y),
                Point::new(b.x - n.x, b.y - n.y),
                Point::new(a.x - n.x, a.y - n.y),
            ]);
            let last = i + 1 == pieces;
            if last && !(line.closed && count > 2) {
                continue;
            }
            let mut m = side(i + 1);
            let mut n = n;
            // Corners stick out on the side away from the turn.
            if n.x * m.y - n.y * m.x > 0.0 {
                n = Point::new(-n.x, -n.y);
                m = Point::new(-m.x, -m.y);
            }
            let cos = (n.x * m.x + n.y * m.y) / (r * r);
            let (p, q) = (
                Point::new(b.x + n.x, b.y + n.y),
                Point::new(b.x + m.x, b.y + m.y),
            );
            // The tip is 1 / cos(half the turn) times the half width away.
            if cos > 0.9999 {
                continue;
            } else if 2.0 / (1.0 + cos) <= MITER_LIMIT * MITER_LIMIT {
                let k = 1.0 / (1.0 + cos);
                let tip = Point::new(b.x + (n.x + m.x) * k, b.y + (n.y + m.y) * k);
                piece(&[b, p, tip, q]);
            } else {
                piece(&[b, p, q]);
            }
        }
    }
    out
}

/// Mixes one pixel, both multiplied by their alpha, as the PDF and CSS rules
/// for blend modes say.
fn blended(below: [u8; 4], top: [u8; 4], alpha: f32, blend: Blend) -> [u8; 4] {
    let part = |p: [u8; 4], i: usize| f32::from(p[i]) / 255.0;
    let (sa, ba) = (part(top, 3) * alpha, part(below, 3));
    let plain = |p: [u8; 4]| {
        let a = part(p, 3).max(1.0 / 255.0);
        [0, 1, 2].map(|i| (part(p, i) / a).min(1.0))
    };
    let (s, b) = (plain(top), plain(below));
    let mixed = mix(b, s, blend);
    let mut out = [0; 4];
    for i in 0..3 {
        let v = sa * (1.0 - ba) * s[i] + sa * ba * mixed[i] + (1.0 - sa) * ba * b[i];
        out[i] = (v * 255.0 + 0.5) as u8;
    }
    out[3] = ((sa + ba * (1.0 - sa)) * 255.0 + 0.5) as u8;
    out
}

/// The blend function: colours below and on top, from 0 to 1.
fn mix(b: [f32; 3], s: [f32; 3], blend: Blend) -> [f32; 3] {
    let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    fn hard(b: f32, s: f32) -> f32 {
        if s <= 0.5 {
            b * 2.0 * s
        } else {
            let s = 2.0 * s - 1.0;
            b + s - b * s
        }
    }
    match blend {
        Blend::Normal => s,
        Blend::Multiply => each(|b, s| b * s),
        Blend::Screen => each(|b, s| b + s - b * s),
        Blend::Overlay => each(|b, s| hard(s, b)),
        Blend::Darken => each(f32::min),
        Blend::Lighten => each(f32::max),
        Blend::ColorDodge => each(|b, s| {
            if b == 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }),
        Blend::ColorBurn => each(|b, s| {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }),
        Blend::HardLight => each(hard),
        Blend::SoftLight => each(|b, s| {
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
        Blend::Difference => each(|b, s| (b - s).abs()),
        Blend::Exclusion => each(|b, s| b + s - 2.0 * b * s),
        Blend::Hue => with_light(with_range(s, range(b)), light(b)),
        Blend::Saturation => with_light(with_range(b, range(s)), light(b)),
        Blend::Color => with_light(s, light(b)),
        Blend::Luminosity => with_light(b, light(s)),
    }
}

fn light(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn low_high(c: [f32; 3]) -> (f32, f32) {
    (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]))
}

/// The saturation of a colour, as the blend modes count it.
fn range(c: [f32; 3]) -> f32 {
    let (low, high) = low_high(c);
    high - low
}

fn with_range(c: [f32; 3], range: f32) -> [f32; 3] {
    let (low, high) = low_high(c);
    if high <= low {
        return [0.0; 3];
    }
    c.map(|v| (v - low) * range / (high - low))
}

fn with_light(c: [f32; 3], wanted: f32) -> [f32; 3] {
    let d = wanted - light(c);
    let c = c.map(|v| v + d);
    let (l, (low, high)) = (light(c), low_high(c));
    let c = if low < 0.0 {
        c.map(|v| l + (v - l) * l / (l - low))
    } else {
        c
    };
    if high > 1.0 {
        c.map(|v| l + (v - l) * (1.0 - l) / (high - l))
    } else {
        c
    }
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;
