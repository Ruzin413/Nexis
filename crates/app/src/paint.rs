//! Paints the engine's display list with GPUI primitives.

use std::{borrow::Cow, collections::HashMap, rc::Rc, sync::Arc};

use ed_render::{Color, DisplayList, FontId, Glyph, Item, PathCmd, Rect};
use ed_text::Shaper;
use gpui::{
    App, Bounds, Corners, FillOptions, FillRule, GlyphId, Image, ImageFormat, PathBuilder,
    PathStyle, Pixels, RenderImage, Window, fill, point, px, rgba, size,
};

use crate::options::GlyphMode;
use crate::raster;

/// The files `ed_text::TextShaper::bundled` loads, in its `FontId` order,
/// with their family names and units per em.
const ATLAS_FONTS: [(&[u8], &str, u32); 2] = [
    (
        include_bytes!("../../../assets/fonts/Carlito-Regular.ttf"),
        "Carlito",
        2048,
    ),
    (
        include_bytes!("../../../assets/fonts/NotoSansDevanagari-Regular.ttf"),
        "Noto Sans Devanagari",
        1000,
    ),
];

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
    pub stats: FrameStats,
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

/// Registers the bundled fonts with GPUI and checks that each name now
/// resolves to that font, not to a fallback or a different installed copy.
fn atlas_fonts(cx: &App) -> Vec<Option<gpui::FontId>> {
    let text = cx.text_system();
    let data = ATLAS_FONTS.iter().map(|f| Cow::Borrowed(f.0)).collect();
    if text.add_fonts(data).is_err() {
        return vec![None; ATLAS_FONTS.len()];
    }
    ATLAS_FONTS
        .iter()
        .map(|&(_, family, units)| {
            let id = text.resolve_font(&gpui::font(family));
            let same = text
                .get_font_for_id(id)
                .is_some_and(|f| f.family.as_ref() == family)
                && text.units_per_em(id) == units;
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
