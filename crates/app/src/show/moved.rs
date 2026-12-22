//! Shapes that grow, turn or are uncovered in the show, as pictures: each is
//! drawn once and then only its picture is moved.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::Media;
use ed_model::slides::SlideId;
use ed_render::Rect;
use ed_slides::transitions::{Of, Piece, pieces};
use ed_slides::{Shown, SlideScene, Tint, tint_items};
use ed_text::Shaper;
use gpui::{
    Bounds, ContentMask, Corners, Div, RenderImage, Window, div, point, prelude::*, px, size,
};

use super::change::{whole_of, within};
use super::fit;
use crate::canvas::{Area, Canvas};
use crate::paint::Painter;

/// A shape's picture and the part of the slide it shows, in slide pixels.
struct Still {
    canvas: Canvas,
    image: Option<Arc<RenderImage>>,
    /// Pixels per slide pixel.
    scale: f32,
}

/// Slide, first item, and a number for the last item, the size and tints.
type Key = (SlideId, usize, u64);

/// The pictures of the shapes that move now.
#[derive(Default)]
pub struct Moved {
    kept: HashMap<Key, (Still, u64)>,
    /// Turned ones are made for one frame.
    turned: Vec<(Arc<RenderImage>, u64)>,
    frame: u64,
}

impl Moved {
    /// Frees what the last frame did not show.
    pub fn next_frame(&mut self, window: &mut Window) {
        let frame = self.frame;
        self.frame += 1;
        self.turned.retain(|(image, at)| {
            let old = *at < frame;
            if old {
                window.drop_image(image.clone()).ok();
            }
            !old
        });
        self.kept.retain(|_, (still, used)| {
            let old = *used < frame;
            if old && let Some(image) = still.image.take() {
                window.drop_image(image).ok();
            }
            !old
        });
    }

    /// The items `range` of a slide's drawing as layers, `scale` pixels per
    /// slide pixel.
    pub fn part<S: Shaper>(
        &mut self,
        (slide, range): (SlideId, Range<usize>),
        shown: &Shown,
        scene: &SlideScene,
        scale: f32,
        painter: &mut Painter,
        with: (&S, Option<&BTreeMap<String, Media>>),
    ) -> Vec<Div> {
        let page = (scene.width, scene.height);
        let id = scene.parts.iter().find(|p| p.1 == range).map(|p| p.0);
        let frame = id.and_then(|id| scene.shape(id)).map(|b| b.bounds());
        // Sharp where it grows, in steps so that it is drawn seldom.
        let large = shown.sx.abs().max(shown.sy.abs()).clamp(1.0, 4.0);
        let scale = scale * ((large * 2.0 - 0.01).ceil() / 2.0);
        let Some(items) = scene.items.get(range.clone()) else {
            return Vec::new();
        };
        let mut area: Option<Rect> = None;
        for b in items.iter().filter_map(|i| i.bounds()) {
            area = Some(match area {
                None => b,
                Some(a) => {
                    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                    let (r, d) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
                    Rect::new(x, y, r - x, d - y)
                }
            });
        }
        let Some(area) = area else { return Vec::new() };
        let scale = scale.min((8e6 / (area.w * area.h).max(1.0)).sqrt());
        let mut key = std::hash::DefaultHasher::new();
        (range.end, (scale * 100.0) as u32).hash(&mut key);
        for (i, t) in shown.tints.iter().enumerate() {
            if let Some((tint, k)) = t {
                let v = match tint {
                    Tint::To(c) => [*c as f32, 0.0, 0.0],
                    Tint::By(h, s, l) => [*h, *s, *l],
                };
                (i, v.map(f32::to_bits), k.to_bits()).hash(&mut key);
            }
        }
        let key = (slide, range.start, key.finish());
        self.layers(key, shown, frame.unwrap_or_default(), page, || {
            let r = Rect::new(
                area.x * scale - 1.0,
                area.y * scale - 1.0,
                area.w * scale + 2.0,
                area.h * scale + 2.0,
            );
            let mut items = items.to_vec();
            tint_items(&mut items, &shown.tints);
            let clear = ed_render::Color(0);
            let canvas = painter.drawn_on(&items, scale, Area::around(r), clear, with);
            Still {
                image: canvas.image(),
                canvas,
                scale,
            }
        })
    }

    /// Frees all of it.
    pub fn drop_from(self, window: &mut Window) {
        let kept = self.kept.into_values().filter_map(|(s, _)| s.image);
        for image in kept.chain(self.turned.into_iter().map(|t| t.0)) {
            window.drop_image(image).ok();
        }
    }

    /// The layers of a shape at a moment. `frame` is where it is without
    /// effects, `page` how large the slide is; `draw` makes its picture.
    fn layers(
        &mut self,
        key: Key,
        shown: &Shown,
        frame: Rect,
        page: (f32, f32),
        draw: impl FnOnce() -> Still,
    ) -> Vec<Div> {
        let now = self.frame;
        let (still, used) = self.kept.entry(key).or_insert_with(|| (draw(), now));
        *used = now;
        let area = still.canvas.area;
        let s = still.scale.max(1e-6);
        let mut place = Rect::new(
            area.left as f32 / s,
            area.top as f32 / s,
            area.width as f32 / s,
            area.height as f32 / s,
        );
        let center = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        let upright = shown.turn == 0.0 && shown.shear == 0.0;
        let image = if upright && shown.sx >= 0.0 && shown.sy >= 0.0 {
            place = Rect::new(
                center.0 + (place.x - center.0) * shown.sx,
                center.1 + (place.y - center.1) * shown.sy,
                place.w * shown.sx,
                place.h * shown.sy,
            );
            still.image.clone()
        } else {
            let turned = turned(&still.canvas, (center.0 * s, center.1 * s), shown);
            let area = turned.area;
            place = Rect::new(
                area.left as f32 / s,
                area.top as f32 / s,
                area.width as f32 / s,
                area.height as f32 / s,
            );
            let image = turned.image();
            self.turned.extend(image.clone().map(|i| (i, now)));
            image
        };
        let Some(image) = image else {
            return Vec::new();
        };
        (place.x, place.y) = (place.x + shown.dx, place.y + shown.dy);
        let all = Rect::new(0.0, 0.0, 1.0, 1.0);
        let mut seen = match shown.mask {
            Some((mask, k)) => pieces(mask, k, place.w / place.h.max(1.0), 0),
            None => vec![Piece {
                of: Of::New,
                from: all,
                to: all,
                alpha: 1.0,
                shade: 0.0,
            }],
        };
        seen.retain(|p| p.of == Of::New && p.alpha > 0.0);
        seen.chunk_by(|a, b| a.alpha == b.alpha)
            .map(|run| {
                let (run, image) = (run.to_vec(), image.clone());
                let alpha = run[0].alpha * shown.alpha;
                let painted = gpui::canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                        let (s, corner) = fit(w, h, page.0, page.1);
                        let on = |r: Rect| {
                            Bounds::new(
                                point(
                                    b.origin.x + px(corner.x + r.x * s),
                                    b.origin.y + px(corner.y + r.y * s),
                                ),
                                size(px(r.w * s), px(r.h * s)),
                            )
                        };
                        let bounds = on(Rect::new(0.0, 0.0, page.0, page.1));
                        let shape = on(place);
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            for p in &run {
                                let whole = within(shape, whole_of(p.from, p.to));
                                let to = within(shape, p.to);
                                window
                                    .paint_image(
                                        to,
                                        whole,
                                        Corners::default(),
                                        image.clone(),
                                        0,
                                        false,
                                    )
                                    .ok();
                            }
                        });
                    },
                );
                let layer = div().absolute().size_full().opacity(alpha);
                layer.child(painted.size_full())
            })
            .collect()
    }
}

/// A picture made wider and higher, leaned and turned about `center`, all
/// in pixels.
pub fn turned(from: &Canvas, center: (f32, f32), shown: &Shown) -> Canvas {
    let (sin, cos) = shown.turn.to_radians().sin_cos();
    // First the size, then the lean, then the turn.
    let there = |x: f32, y: f32| {
        let (x, y) = ((x - center.0) * shown.sx, (y - center.1) * shown.sy);
        let x = x + shown.shear * y;
        (center.0 + x * cos - y * sin, center.1 + x * sin + y * cos)
    };
    let a = from.area;
    let (l, t) = (a.left as f32, a.top as f32);
    let (r, b) = (l + a.width as f32, t + a.height as f32);
    let corners = [there(l, t), there(r, t), there(r, b), there(l, b)];
    let least = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MAX, f32::min);
    let most = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max);
    let (x0, y0) = (least(|p| p.0), least(|p| p.1));
    let mut area = Area::around(Rect::new(x0, y0, most(|p| p.0) - x0, most(|p| p.1) - y0));
    // Nothing on a screen is larger.
    if area.width * area.height > 16_000_000 {
        (area.width, area.height) = (0, 0);
    }
    let mut out = Canvas::new(area, ed_render::Color(0));
    if shown.sx.abs() < 1e-4 || shown.sy.abs() < 1e-4 || area.width == 0 {
        return out;
    }
    let at = |x: i32, y: i32| -> [f32; 4] {
        if x < 0 || y < 0 || x as usize >= a.width || y as usize >= a.height {
            return [0.0; 4];
        }
        from.pixels[y as usize * a.width + x as usize].map(f32::from)
    };
    for (row, line) in out.pixels.chunks_exact_mut(area.width).enumerate() {
        let y = (area.top + row as i32) as f32 + 0.5 - center.1;
        for (column, pixel) in line.iter_mut().enumerate() {
            let x = (area.left + column as i32) as f32 + 0.5 - center.0;
            let (u, v) = (x * cos + y * sin, y * cos - x * sin);
            let u = (u - shown.shear * v) / shown.sx + center.0 - l - 0.5;
            let v = v / shown.sy + center.1 - t - 0.5;
            if u < -1.0 || v < -1.0 || u > a.width as f32 || v > a.height as f32 {
                continue;
            }
            let (i, j) = (u.floor(), v.floor());
            let (p, q) = (u - i, v - j);
            let (i, j) = (i as i32, j as i32);
            let (c00, c10) = (at(i, j), at(i + 1, j));
            let (c01, c11) = (at(i, j + 1), at(i + 1, j + 1));
            *pixel = std::array::from_fn(|n| {
                let above = c00[n] + (c10[n] - c00[n]) * p;
                let below = c01[n] + (c11[n] - c01[n]) * p;
                (above + (below - above) * q).round() as u8
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three by one: red, green, blue.
    fn colors() -> Canvas {
        let area = Area {
            left: 0,
            top: 0,
            width: 3,
            height: 1,
        };
        let mut c = Canvas::new(area, ed_render::Color(0));
        c.pixels = vec![[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        c
    }

    fn put(shown: Shown) -> (Area, Vec<[u8; 4]>) {
        let c = turned(&colors(), (1.5, 0.5), &shown);
        (c.area, c.pixels)
    }

    fn solid(pixels: &[[u8; 4]]) -> Vec<[u8; 4]> {
        pixels.iter().copied().filter(|p| p[3] > 200).collect()
    }

    #[test]
    fn a_half_turn_and_a_mirror_turn_the_row_around() {
        let back = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255]];
        let half = put(Shown {
            turn: 180.0,
            ..Shown::default()
        });
        assert_eq!(solid(&half.1), back);
        let mirror = put(Shown {
            sx: -1.0,
            ..Shown::default()
        });
        assert_eq!(solid(&mirror.1), back);
    }

    #[test]
    fn a_quarter_turn_stands_the_row_up() {
        let (area, pixels) = put(Shown {
            turn: 90.0,
            ..Shown::default()
        });
        assert!(area.height >= 3 && area.top <= -1);
        // Clockwise: the left end is at the top.
        let all = solid(&pixels);
        assert_eq!(all, colors().pixels);
    }

    #[test]
    fn nothing_is_left_of_what_has_no_size() {
        let (_, pixels) = put(Shown {
            sx: 0.0,
            turn: 10.0,
            ..Shown::default()
        });
        assert!(pixels.iter().all(|p| *p == [0; 4]));
    }
}
