//! Paints the engine's display list with GPUI primitives.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    rc::Rc,
    sync::Arc,
};

use ed_model::doc::Media;

use ed_render::{Affine, Color, DisplayList, FontId, Glyph, Item, PathCmd, Rect};
use ed_text::{BUNDLED, Shaper};
use gpui::{
    App, Bounds, Corners, FillOptions, FillRule, GlyphId, Image, ImageFormat, PathBuilder,
    PathStyle, Pixels, RenderImage, Window, fill, point, px, rgba, size,
};

use crate::options::GlyphMode;
use crate::raster;

/// Horizontal glyph positions are kept to a quarter of a device pixel.
const SUBPIXEL_STEPS: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct OutlineKey {
    font: FontId,
    glyph: u32,
    size: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ImageKey {
    outline: OutlineKey,
    phase: u8,
    color: u32,
}

#[derive(Clone)]
struct GlyphImage {
    image: Arc<RenderImage>,
    left: i32,
    top: i32,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub glyphs: usize,
    pub rasterised: usize,
}

pub struct Painter {
    pub mode: GlyphMode,
    outlines: HashMap<OutlineKey, Rc<[PathCmd]>>,
    /// `None` for glyphs with nothing to paint, such as spaces.
    images: HashMap<ImageKey, Option<GlyphImage>>,
    image_scale: f32,
    /// GPUI's ids for our fonts, by our `FontId`; `None` where GPUI did not
    /// load the same font, and those glyphs are painted as paths.
    atlas_fonts: Option<Vec<Option<gpui::FontId>>>,
    /// Decoded pictures by media key and the address and length of their
    /// bytes; `None` for formats that cannot be shown.
    pictures: HashMap<(String, usize, usize), Option<Arc<RenderImage>>>,
    pub stats: FrameStats,
}

/// GPUI's format for a picture's MIME type.
pub fn image_format(content_type: &str) -> Option<ImageFormat> {
    Some(match content_type.to_ascii_lowercase().as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/bmp" => ImageFormat::Bmp,
        "image/tiff" => ImageFormat::Tiff,
        "image/webp" => ImageFormat::Webp,
        _ => return None,
    })
}

/// Split a device x coordinate into a whole pixel and a subpixel phase.
pub fn subpixel(x: f32) -> (i32, u8) {
    let steps = (x * SUBPIXEL_STEPS).round();
    let whole = (steps / SUBPIXEL_STEPS).floor();
    (whole as i32, (steps - whole * SUBPIXEL_STEPS) as u8)
}

/// Round a logical coordinate to the nearest device pixel.
pub fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

/// The rectangle a straight line covers, if it is horizontal or vertical.
pub fn axis_line_rect(from: ed_render::Point, to: ed_render::Point, width: f32) -> Option<Rect> {
    if from.y == to.y {
        let x = from.x.min(to.x);
        Some(Rect {
            x,
            y: from.y - width / 2.0,
            w: (to.x - from.x).abs(),
            h: width,
        })
    } else if from.x == to.x {
        let y = from.y.min(to.y);
        Some(Rect {
            x: from.x - width / 2.0,
            y,
            w: width,
            h: (to.y - from.y).abs(),
        })
    } else {
        None
    }
}

fn bounds(origin: gpui::Point<Pixels>, r: Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(r.x), origin.y + px(r.y)),
        size(px(r.w), px(r.h)),
    )
}

impl Painter {
    pub fn new(mode: GlyphMode) -> Self {
        Self {
            mode,
            outlines: HashMap::new(),
            images: HashMap::new(),
            image_scale: 0.0,
            atlas_fonts: None,
            pictures: HashMap::new(),
            stats: FrameStats::default(),
        }
    }

    fn outline<S: Shaper>(&mut self, shaper: &S, key: OutlineKey) -> Rc<[PathCmd]> {
        self.outlines
            .entry(key)
            .or_insert_with(|| {
                shaper
                    .outline(key.font, key.glyph, f32::from_bits(key.size))
                    .into()
            })
            .clone()
    }

    pub fn paint<S: Shaper>(
        &mut self,
        list: &DisplayList,
        origin: gpui::Point<Pixels>,
        shaper: &S,
        media: Option<&BTreeMap<String, Media>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.stats = FrameStats::default();
        for item in &list.items {
            match item {
                Item::Rect { rect, color } => {
                    window.paint_quad(fill(bounds(origin, *rect), rgba(color.0)));
                }
                Item::Line {
                    from,
                    to,
                    width,
                    color,
                } => {
                    if let Some(r) = axis_line_rect(*from, *to, *width) {
                        window.paint_quad(fill(bounds(origin, r), rgba(color.0)));
                    } else {
                        let mut b = PathBuilder::stroke(px(*width));
                        b.move_to(point(origin.x + px(from.x), origin.y + px(from.y)));
                        b.line_to(point(origin.x + px(to.x), origin.y + px(to.y)));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, rgba(color.0));
                        }
                    }
                }
                Item::Image { rect, media: key } => {
                    let b = bounds(origin, *rect);
                    match self.picture(media, key, cx) {
                        Some(image) => {
                            window
                                .paint_image(b, b, Corners::default(), image, 0, false)
                                .ok();
                        }
                        None => window.paint_quad(fill(b, rgba(0xd8d8d8ff))),
                    }
                }
                Item::ClippedImage {
                    clip,
                    image,
                    media: key,
                } => {
                    let (clip, image) = (bounds(origin, *clip), bounds(origin, *image));
                    match self.picture(media, key, cx) {
                        Some(picture) => {
                            window
                                .paint_image(clip, image, Corners::default(), picture, 0, false)
                                .ok();
                        }
                        None => window.paint_quad(fill(clip, rgba(0xd8d8d8ff))),
                    }
                }
                Item::Path {
                    cmds,
                    color,
                    stroke,
                } => {
                    let at = |p: ed_render::Point| point(origin.x + px(p.x), origin.y + px(p.y));
                    paint_outline(cmds, at, *stroke, *color, window);
                }
                Item::Rotated {
                    center,
                    degrees,
                    flip_h,
                    flip_v,
                    items,
                } => {
                    let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                    for inner in items {
                        self.paint_turned(inner, &turn, origin, shaper, media, window, cx);
                    }
                }
                Item::Glyphs {
                    origin: run,
                    size,
                    color,
                    glyphs,
                } => {
                    self.stats.glyphs += glyphs.len();
                    let run = point(origin.x + px(run.x), origin.y + px(run.y));
                    match self.mode {
                        GlyphMode::Path => {
                            self.paint_paths(run, *size, *color, glyphs, shaper, window)
                        }
                        GlyphMode::Image => {
                            self.paint_images(run, *size, *color, glyphs, shaper, window, cx)
                        }
                        GlyphMode::Atlas => {
                            self.paint_atlas(run, *size, *color, glyphs, shaper, window, cx)
                        }
                    }
                }
            }
        }
    }

    /// A decoded picture, kept by its key and bytes.
    fn picture(
        &mut self,
        media: Option<&BTreeMap<String, Media>>,
        key: &str,
        cx: &App,
    ) -> Option<Arc<RenderImage>> {
        let m = media?.get(key)?;
        let id = (key.to_owned(), m.bytes.as_ptr() as usize, m.bytes.len());
        self.pictures
            .entry(id)
            .or_insert_with(|| {
                let format = image_format(&m.content_type)?;
                Image::from_bytes(format, m.bytes.to_vec())
                    .to_image_data(cx.svg_renderer())
                    .ok()
            })
            .clone()
    }

    /// An item inside [`Item::Rotated`]: outlines are turned exactly, text
    /// is painted as turned outlines, and pictures fill the box their turned
    /// corners span.
    #[allow(clippy::too_many_arguments)]
    fn paint_turned<S: Shaper>(
        &mut self,
        item: &Item,
        turn: &Affine,
        origin: gpui::Point<Pixels>,
        shaper: &S,
        media: Option<&BTreeMap<String, Media>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let at = |p: ed_render::Point| {
            let q = turn.apply(p);
            point(origin.x + px(q.x), origin.y + px(q.y))
        };
        match item {
            Item::Rect { rect, color } => {
                let r = *rect;
                let cmds = [
                    PathCmd::MoveTo(ed_render::Point::new(r.x, r.y)),
                    PathCmd::LineTo(ed_render::Point::new(r.x + r.w, r.y)),
                    PathCmd::LineTo(ed_render::Point::new(r.x + r.w, r.y + r.h)),
                    PathCmd::LineTo(ed_render::Point::new(r.x, r.y + r.h)),
                    PathCmd::Close,
                ];
                paint_outline(&cmds, at, None, *color, window);
            }
            Item::Line {
                from,
                to,
                width,
                color,
            } => {
                let cmds = [PathCmd::MoveTo(*from), PathCmd::LineTo(*to)];
                paint_outline(&cmds, at, Some(*width), *color, window);
            }
            Item::Path {
                cmds,
                color,
                stroke,
            } => paint_outline(cmds, at, *stroke, *color, window),
            Item::Glyphs {
                origin: run,
                size,
                color,
                glyphs,
            } => {
                self.stats.glyphs += glyphs.len();
                let mut cmds = Vec::new();
                for g in glyphs {
                    let outline = self.outline(
                        shaper,
                        OutlineKey {
                            font: g.font,
                            glyph: g.id,
                            size: size.to_bits(),
                        },
                    );
                    let (ox, oy) = (run.x + g.x, run.y + g.y);
                    let shift = |p: ed_render::Point| ed_render::Point::new(p.x + ox, p.y + oy);
                    cmds.extend(outline.iter().map(|c| match *c {
                        PathCmd::MoveTo(p) => PathCmd::MoveTo(shift(p)),
                        PathCmd::LineTo(p) => PathCmd::LineTo(shift(p)),
                        PathCmd::QuadTo(a, p) => PathCmd::QuadTo(shift(a), shift(p)),
                        PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(shift(a), shift(b), shift(p)),
                        PathCmd::Close => PathCmd::Close,
                    }));
                }
                paint_outline(&cmds, at, None, *color, window);
            }
            Item::Image { rect, media: key }
            | Item::ClippedImage {
                clip: rect,
                media: key,
                ..
            } => {
                let corners = [
                    turn.apply(ed_render::Point::new(rect.x, rect.y)),
                    turn.apply(ed_render::Point::new(rect.x + rect.w, rect.y)),
                    turn.apply(ed_render::Point::new(rect.x, rect.y + rect.h)),
                    turn.apply(ed_render::Point::new(rect.x + rect.w, rect.y + rect.h)),
                ];
                let (x0, y0) = corners
                    .iter()
                    .fold((f32::MAX, f32::MAX), |(x, y), p| (x.min(p.x), y.min(p.y)));
                let (x1, y1) = corners
                    .iter()
                    .fold((f32::MIN, f32::MIN), |(x, y), p| (x.max(p.x), y.max(p.y)));
                let b = bounds(origin, Rect::new(x0, y0, x1 - x0, y1 - y0));
                match self.picture(media, key, cx) {
                    Some(picture) => {
                        window
                            .paint_image(b, b, Corners::default(), picture, 0, false)
                            .ok();
                    }
                    None => window.paint_quad(fill(b, rgba(0xd8d8d8ff))),
                }
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let inner = turn.then(&Affine::rotation(*center, *degrees, *flip_h, *flip_v));
                for i in items {
                    self.paint_turned(i, &inner, origin, shaper, media, window, cx);
                }
            }
        }
    }

    /// One path per run, from outlines cached per font, glyph and size.
    fn paint_paths<S: Shaper>(
        &mut self,
        run: gpui::Point<Pixels>,
        size: f32,
        color: Color,
        glyphs: &[Glyph],
        shaper: &S,
        window: &mut Window,
    ) {
        let scale = window.scale_factor();
        let baseline = snap(run.y.as_f32(), scale);
        let mut b = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        let mut any = false;
        for g in glyphs {
            let outline = self.outline(
                shaper,
                OutlineKey {
                    font: g.font,
                    glyph: g.id,
                    size: size.to_bits(),
                },
            );
            let (ox, oy) = (run.x.as_f32() + g.x, baseline + g.y);
            let at = |p: ed_render::Point| point(px(p.x + ox), px(p.y + oy));
            for cmd in outline.iter() {
                any = true;
                match *cmd {
                    PathCmd::MoveTo(p) => b.move_to(at(p)),
                    PathCmd::LineTo(p) => b.line_to(at(p)),
                    PathCmd::QuadTo(c, p) => b.curve_to(at(p), at(c)),
                    PathCmd::CubicTo(c1, c2, p) => b.cubic_bezier_to(at(p), at(c1), at(c2)),
                    PathCmd::Close => b.close(),
                }
            }
        }
        if any && let Ok(path) = b.build() {
            window.paint_path(path, rgba(color.0));
        }
    }

    /// Each glyph is an image we rasterised at device resolution, cached per
    /// font, glyph, size, subpixel phase and colour.
    #[allow(clippy::too_many_arguments)]
    fn paint_images<S: Shaper>(
        &mut self,
        run: gpui::Point<Pixels>,
        size: f32,
        color: Color,
        glyphs: &[Glyph],
        shaper: &S,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scale = window.scale_factor();
        if scale != self.image_scale {
            for (_, image) in self.images.drain() {
                if let Some(image) = image {
                    window.drop_image(image.image).ok();
                }
            }
            self.image_scale = scale;
        }
        let device_size = size * scale;
        let baseline = (run.y.as_f32() * scale).round();
        for g in glyphs {
            let (x, phase) = subpixel((run.x.as_f32() + g.x) * scale);
            let y = (baseline + g.y * scale).round() as i32;
            let key = ImageKey {
                outline: OutlineKey {
                    font: g.font,
                    glyph: g.id,
                    size: device_size.to_bits(),
                },
                phase,
                color: color.0,
            };
            let image = match self.images.get(&key) {
                Some(image) => image.clone(),
                None => {
                    let image = self.rasterise(shaper, key, cx);
                    self.stats.rasterised += 1;
                    self.images.insert(key, image.clone());
                    image
                }
            };
            let Some(image) = image else { continue };
            let b = Bounds::new(
                point(
                    px((x + image.left) as f32 / scale),
                    px((y + image.top) as f32 / scale),
                ),
                gpui::size(
                    px(image.width as f32 / scale),
                    px(image.height as f32 / scale),
                ),
            );
            window
                .paint_image(b, b, Corners::default(), image.image, 0, false)
                .ok();
        }
    }

    /// Each glyph from GPUI's glyph atlas, which rasterises it once per size
    /// and subpixel position. Positions and glyph ids are still ours.
    #[allow(clippy::too_many_arguments)]
    fn paint_atlas<S: Shaper>(
        &mut self,
        run: gpui::Point<Pixels>,
        size: f32,
        color: Color,
        glyphs: &[Glyph],
        shaper: &S,
        window: &mut Window,
        cx: &mut App,
    ) {
        let fonts = self
            .atlas_fonts
            .get_or_insert_with(|| atlas_fonts(cx))
            .clone();
        let gpui_color = gpui::Hsla::from(rgba(color.0));
        let baseline = snap(run.y.as_f32(), window.scale_factor());
        let mut missing = Vec::new();
        for g in glyphs {
            match fonts.get(g.font.0 as usize).copied().flatten() {
                Some(font) => {
                    let at = point(run.x + px(g.x), px(baseline + g.y));
                    window
                        .paint_glyph(at, font, GlyphId(g.id), px(size), gpui_color)
                        .ok();
                }
                None => missing.push(*g),
            }
        }
        if !missing.is_empty() {
            self.paint_paths(run, size, color, &missing, shaper, window);
        }
    }

    fn rasterise<S: Shaper>(&mut self, shaper: &S, key: ImageKey, cx: &App) -> Option<GlyphImage> {
        let outline = self.outline(shaper, key.outline);
        let mask = raster::rasterize(&outline, key.phase as f32 / SUBPIXEL_STEPS, 0.0)?;
        let bytes = raster::encode_pam(&mask, key.color);
        let image = Image::from_bytes(ImageFormat::Pnm, bytes)
            .to_image_data(cx.svg_renderer())
            .ok()?;
        Some(GlyphImage {
            image,
            left: mask.left,
            top: mask.top,
            width: mask.width,
            height: mask.height,
        })
    }
}

/// Fills `cmds` (non-zero rule) or strokes them `stroke` wide, each point
/// placed by `at`.
fn paint_outline(
    cmds: &[PathCmd],
    at: impl Fn(ed_render::Point) -> gpui::Point<Pixels>,
    stroke: Option<f32>,
    color: Color,
    window: &mut Window,
) {
    if cmds.is_empty() {
        return;
    }
    let mut b = match stroke {
        Some(w) => PathBuilder::stroke(px(w.max(0.1))),
        None => PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        })),
    };
    for cmd in cmds {
        match *cmd {
            PathCmd::MoveTo(p) => b.move_to(at(p)),
            PathCmd::LineTo(p) => b.line_to(at(p)),
            PathCmd::QuadTo(c, p) => b.curve_to(at(p), at(c)),
            PathCmd::CubicTo(c1, c2, p) => b.cubic_bezier_to(at(p), at(c1), at(c2)),
            PathCmd::Close => b.close(),
        }
    }
    if let Ok(path) = b.build() {
        window.paint_path(path, rgba(color.0));
    }
}

/// Registers the bundled fonts with GPUI and checks that each face now
/// resolves to that font, not to a fallback or a different installed copy.
/// Slanted faces are not fonts of their own, so they are painted as paths.
fn atlas_fonts(cx: &App) -> Vec<Option<gpui::FontId>> {
    let text = cx.text_system();
    let mut data: Vec<Cow<'static, [u8]>> = Vec::new();
    for f in BUNDLED.iter().filter(|f| !f.slanted) {
        if !data.iter().any(|d| std::ptr::eq(d.as_ref(), f.data)) {
            data.push(Cow::Borrowed(f.data));
        }
    }
    if text.add_fonts(data).is_err() {
        return vec![None; BUNDLED.len()];
    }
    BUNDLED
        .iter()
        .map(|face| {
            if face.slanted {
                return None;
            }
            let font = gpui::Font {
                weight: if face.bold {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::NORMAL
                },
                style: if face.italic {
                    gpui::FontStyle::Italic
                } else {
                    gpui::FontStyle::Normal
                },
                ..gpui::font(face.family)
            };
            let id = text.resolve_font(&font);
            let units = ed_text::FontStore::units_per_em_of(face.data);
            let same = text.get_font_for_id(id).is_some_and(|f| {
                f.family.as_ref() == face.family && f.weight == font.weight && f.style == font.style
            }) && Some(text.units_per_em(id)) == units;
            same.then_some(id)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_render::Point;

    #[test]
    fn subpixel_phases() {
        assert_eq!(subpixel(10.0), (10, 0));
        assert_eq!(subpixel(10.26), (10, 1));
        assert_eq!(subpixel(10.5), (10, 2));
        assert_eq!(subpixel(10.74), (10, 3));
        assert_eq!(subpixel(10.9), (11, 0));
        assert_eq!(subpixel(-0.3), (-1, 3));
        assert_eq!(subpixel(-1.0), (-1, 0));
    }

    #[test]
    fn snapping_to_device_pixels() {
        assert_eq!(snap(10.3, 1.0), 10.0);
        assert_eq!(snap(10.3, 2.0), 10.5);
        assert_eq!(snap(10.1, 1.25), 10.4);
        assert_eq!(snap(10.0, 1.5), 10.0);
    }

    #[test]
    fn axis_lines_become_rectangles() {
        let p = |x, y| Point { x, y };
        assert_eq!(
            axis_line_rect(p(10.0, 5.0), p(2.0, 5.0), 2.0),
            Some(Rect {
                x: 2.0,
                y: 4.0,
                w: 8.0,
                h: 2.0
            })
        );
        assert_eq!(
            axis_line_rect(p(3.0, 9.0), p(3.0, 1.0), 1.0),
            Some(Rect {
                x: 2.5,
                y: 1.0,
                w: 1.0,
                h: 8.0
            })
        );
        assert_eq!(axis_line_rect(p(0.0, 0.0), p(1.0, 1.0), 1.0), None);
    }

    #[test]
    fn pam_glyph_decodes_through_gpui() {
        let mask = raster::rasterize(
            &[
                PathCmd::MoveTo(Point { x: 0.0, y: 0.0 }),
                PathCmd::LineTo(Point { x: 2.0, y: 0.0 }),
                PathCmd::LineTo(Point { x: 2.0, y: 1.0 }),
                PathCmd::LineTo(Point { x: 0.0, y: 1.0 }),
            ],
            0.5,
            0.0,
        )
        .unwrap();
        let bytes = raster::encode_pam(&mask, 0x11_22_33_ff);
        let svg = gpui::SvgRenderer::new(Arc::new(()));
        let image = Image::from_bytes(ImageFormat::Pnm, bytes)
            .to_image_data(svg)
            .unwrap();
        assert_eq!(image.size(0), gpui::size(3.into(), 1.into()));
        // BGRA after decoding.
        assert_eq!(
            image.as_bytes(0).unwrap(),
            &[
                0x33, 0x22, 0x11, 128, 0x33, 0x22, 0x11, 255, 0x33, 0x22, 0x11, 128
            ]
        );
    }
}
