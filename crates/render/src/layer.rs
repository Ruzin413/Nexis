//! Gradients, freely placed pictures and layers.
//!
//! The app's painter draws all of them; a painter that has no way to can show
//! what [`Item::plain`] gives instead.
//!
//! ```
//! use ed_render::{Affine, Blend, Color, Gradient, GradientLine, Item, Layer, Point, rect_path};
//!
//! // A box from blue at the left to white at the right.
//! let fade = Item::Gradient {
//!     cmds: rect_path(ed_render::Rect::new(10.0, 10.0, 200.0, 80.0)),
//!     gradient: Gradient::new(
//!         GradientLine::Linear { from: Point::new(10.0, 0.0), to: Point::new(210.0, 0.0) },
//!         vec![(0.0, Color(0x4472C4FF)), (1.0, Color(0xFFFFFFFF))],
//!     ),
//! };
//! // A picture leaning to the right, 100 wide and 50 high.
//! let leaning = Item::Picture {
//!     media: "photo".into(),
//!     map: Affine([100.0, 0.0, -20.0, 50.0, 40.0, 10.0]),
//! };
//! // Both at half strength, cut to a triangle.
//! let layer = Item::Layer(Layer {
//!     clip: Some(vec![
//!         ed_render::PathCmd::MoveTo(Point::new(0.0, 0.0)),
//!         ed_render::PathCmd::LineTo(Point::new(200.0, 0.0)),
//!         ed_render::PathCmd::LineTo(Point::new(0.0, 100.0)),
//!     ]),
//!     alpha: 0.5,
//!     blend: Blend::Normal,
//!     items: vec![fade, leaning],
//! });
//! assert!(layer.bounds().is_some());
//! ```

use crate::{Affine, Color, Item, PathCmd, Point, Rect, Scale};

/// Colours along a line or between two circles.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub line: GradientLine,
    /// Places from 0 to 1, not falling, and their colours. Between two the
    /// colour is mixed; two at one place make a hard edge. Without any,
    /// nothing is painted.
    pub stops: Vec<(f32, Color)>,
    /// Whether the first colour goes on before the start, and the last one
    /// after the end. Where not, nothing is painted.
    pub extend: (bool, bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientLine {
    /// The colour changes from `from` to `to` and is the same across.
    Linear { from: Point, to: Point },
    /// The colour changes from one circle to the other. A plain radial
    /// gradient has both at the same centre and the first with radius 0.
    Radial {
        from: Point,
        from_radius: f32,
        to: Point,
        to_radius: f32,
    },
}

/// How the colours of a layer mix with what is below it. The names are those
/// of the PDF and CSS blend modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// Items painted as one: first over nothing, then as a whole onto what is
/// below. So overlapping items of a layer with an `alpha` do not show through
/// each other.
///
/// On a page drawn by the app as one picture (PDF pages), `blend` mixes with
/// everything below. In a list painted by GPUI it mixes with the earlier
/// items of the layer around it only, for GPUI cannot read back the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Shows only what is inside this outline (non-zero rule), in the units
    /// of the items.
    pub clip: Option<Vec<PathCmd>>,
    /// From 0, not there, to 1.
    pub alpha: f32,
    pub blend: Blend,
    pub items: Vec<Item>,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            clip: None,
            alpha: 1.0,
            blend: Blend::Normal,
            items: Vec::new(),
        }
    }
}

/// The outline of a rectangle.
pub fn rect_path(r: Rect) -> Vec<PathCmd> {
    vec![
        PathCmd::MoveTo(Point::new(r.x, r.y)),
        PathCmd::LineTo(Point::new(r.x + r.w, r.y)),
        PathCmd::LineTo(Point::new(r.x + r.w, r.y + r.h)),
        PathCmd::LineTo(Point::new(r.x, r.y + r.h)),
        PathCmd::Close,
    ]
}

impl PathCmd {
    /// The command with every point moved by `map`.
    pub fn map(self, mut map: impl FnMut(Point) -> Point) -> PathCmd {
        match self {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(map(p)),
            PathCmd::LineTo(p) => PathCmd::LineTo(map(p)),
            PathCmd::QuadTo(a, p) => PathCmd::QuadTo(map(a), map(p)),
            PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(map(a), map(b), map(p)),
            PathCmd::Close => PathCmd::Close,
        }
    }
}

/// The box around the points of an outline, control points included.
pub fn path_bounds(cmds: &[PathCmd]) -> Option<Rect> {
    let mut area = Area::default();
    for cmd in cmds {
        cmd.map(|p| {
            area.add(p);
            p
        });
    }
    area.rect()
}

#[derive(Default)]
struct Area(Option<[f32; 4]>);

impl Area {
    fn add(&mut self, p: Point) {
        let [x0, y0, x1, y1] = self.0.unwrap_or([p.x, p.y, p.x, p.y]);
        self.0 = Some([x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)]);
    }

    fn add_rect(&mut self, r: Rect) {
        self.add(Point::new(r.x, r.y));
        self.add(Point::new(r.x + r.w, r.y + r.h));
    }

    fn rect(&self) -> Option<Rect> {
        self.0
            .map(|[x0, y0, x1, y1]| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

impl Gradient {
    /// A gradient whose end colours go on past its ends.
    pub fn new(line: GradientLine, stops: Vec<(f32, Color)>) -> Self {
        Self {
            line,
            stops,
            extend: (true, true),
        }
    }

    /// Where along the gradient a point lies: 0 at the start, 1 at the end.
    /// `None` where nothing is painted.
    pub fn place(&self, p: Point) -> Option<f32> {
        let t = match self.line {
            GradientLine::Linear { from, to } => {
                let (dx, dy) = (to.x - from.x, to.y - from.y);
                let length = dx * dx + dy * dy;
                if length <= 0.0 {
                    return None;
                }
                ((p.x - from.x) * dx + (p.y - from.y) * dy) / length
            }
            GradientLine::Radial {
                from,
                from_radius: r0,
                to,
                to_radius: r1,
            } => {
                // The largest t whose circle runs through p, with a radius
                // that is not negative and a place where there is paint.
                let (dx, dy, dr) = (to.x - from.x, to.y - from.y, r1 - r0);
                let (x, y) = (p.x - from.x, p.y - from.y);
                let a = dx * dx + dy * dy - dr * dr;
                let b = x * dx + y * dy + r0 * dr;
                let c = x * x + y * y - r0 * r0;
                let fits = |t: f32| {
                    t.is_finite()
                        && r0 + t * dr >= 0.0
                        && (t >= 0.0 || self.extend.0)
                        && (t <= 1.0 || self.extend.1)
                };
                if a.abs() < 1e-6 {
                    let t = c / (2.0 * b);
                    if !fits(t) {
                        return None;
                    }
                    t
                } else {
                    let root = b * b - a * c;
                    if root < 0.0 {
                        return None;
                    }
                    let root = root.sqrt();
                    let (s, t) = ((b + root) / a, (b - root) / a);
                    let (high, low) = if s > t { (s, t) } else { (t, s) };
                    [high, low].into_iter().find(|t| fits(*t))?
                }
            }
        };
        if !t.is_finite() || (t < 0.0 && !self.extend.0) || (t > 1.0 && !self.extend.1) {
            return None;
        }
        Some(t.clamp(0.0, 1.0))
    }

    /// The colour at a place from 0 to 1.
    pub fn color(&self, t: f32) -> Option<Color> {
        let after = self.stops.partition_point(|(at, _)| *at <= t);
        let next = self.stops.get(after);
        let Some(&(at, color)) = after.checked_sub(1).and_then(|i| self.stops.get(i)) else {
            return next.map(|(_, color)| *color);
        };
        let Some(&(end, other)) = next else {
            return Some(color);
        };
        let part = ((t - at) / (end - at)).clamp(0.0, 1.0);
        let mix =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
        let (a, b) = (color.0.to_be_bytes(), other.0.to_be_bytes());
        Some(Color(u32::from_be_bytes([
            mix(a[0], b[0]),
            mix(a[1], b[1]),
            mix(a[2], b[2]),
            mix(a[3], b[3]),
        ])))
    }

    /// The gradient moved by a map that keeps angles, such as a scaling or a
    /// turn. Under other maps the circles would have to become ellipses.
    pub fn map(&self, map: &Affine) -> Gradient {
        let [a, b, c, d, ..] = map.0;
        let grow = (a * d - b * c).abs().sqrt();
        Gradient {
            line: match self.line {
                GradientLine::Linear { from, to } => GradientLine::Linear {
                    from: map.apply(from),
                    to: map.apply(to),
                },
                GradientLine::Radial {
                    from,
                    from_radius,
                    to,
                    to_radius,
                } => GradientLine::Radial {
                    from: map.apply(from),
                    from_radius: from_radius * grow,
                    to: map.apply(to),
                    to_radius: to_radius * grow,
                },
            },
            ..self.clone()
        }
    }
}

impl From<Scale> for Affine {
    fn from(s: Scale) -> Affine {
        Affine([s.s, 0.0, 0.0, s.s, s.dx, s.dy])
    }
}

fn faded(color: Color, alpha: f32) -> Color {
    let a = (color.0 & 0xff) as f32 * alpha.clamp(0.0, 1.0);
    Color(color.0 & !0xff | a.round() as u32)
}

impl Item {
    /// The box the item paints in, or `None` when it paints nothing. Glyphs
    /// count with one and a half times their size around their origins.
    pub fn bounds(&self) -> Option<Rect> {
        let mut area = Area::default();
        match self {
            Item::Rect { rect, .. } | Item::Image { rect, .. } => area.add_rect(*rect),
            Item::ClippedImage { clip, image, .. } => return overlap(*clip, *image),
            Item::Line {
                from, to, width, ..
            } => {
                let r = width.abs() / 2.0;
                for p in [from, to] {
                    area.add_rect(Rect::new(p.x - r, p.y - r, 2.0 * r, 2.0 * r));
                }
            }
            Item::Glyphs {
                origin,
                size,
                glyphs,
                ..
            } => {
                let r = size.abs() * 1.5;
                for g in glyphs {
                    let (x, y) = (origin.x + g.x, origin.y + g.y);
                    area.add_rect(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r));
                }
            }
            Item::Path { cmds, stroke, .. } => {
                let r = path_bounds(cmds)?;
                // Mitred corners reach up to four times half the width out.
                let out = stroke.map_or(0.0, |w| w.abs() * 2.0);
                area.add_rect(Rect::new(
                    r.x - out,
                    r.y - out,
                    r.w + 2.0 * out,
                    r.h + 2.0 * out,
                ));
            }
            Item::Gradient { cmds, .. } => return path_bounds(cmds),
            Item::Picture { map, .. } => {
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    area.add(map.apply(Point::new(x, y)));
                }
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                for r in items.iter().filter_map(Item::bounds) {
                    rect_path(r).into_iter().for_each(|cmd| {
                        cmd.map(|p| {
                            area.add(turn.apply(p));
                            p
                        });
                    });
                }
            }
            Item::Layer(layer) => {
                let boxes = layer.items.iter().filter_map(Item::bounds);
                boxes.for_each(|r| area.add_rect(r));
                return match &layer.clip {
                    Some(clip) => overlap(area.rect()?, path_bounds(clip)?),
                    None => area.rect(),
                };
            }
        }
        area.rect()
    }

    /// For painters without gradients, turned pictures and layers: simpler
    /// items in place of this one. A gradient becomes its middle colour, a
    /// picture fills the box around its place, and a layer gives its items
    /// without the clip, each with the alpha. Other items stay as they are.
    pub fn plain(&self) -> Vec<Item> {
        match self {
            Item::Gradient { cmds, gradient } => {
                let color = gradient.color(0.5).map(|color| Item::Path {
                    cmds: cmds.clone(),
                    color,
                    stroke: None,
                });
                color.into_iter().collect()
            }
            Item::Picture { media, .. } => {
                let image = self.bounds().map(|rect| Item::Image {
                    rect,
                    media: media.clone(),
                });
                image.into_iter().collect()
            }
            Item::Layer(layer) => {
                let mut items: Vec<Item> = layer.items.iter().flat_map(Item::plain).collect();
                items.iter_mut().for_each(|item| item.fade(layer.alpha));
                items
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => vec![Item::Rotated {
                center: *center,
                degrees: *degrees,
                flip_h: *flip_h,
                flip_v: *flip_v,
                items: items.iter().flat_map(Item::plain).collect(),
            }],
            other => vec![other.clone()],
        }
    }

    /// Lets the item show through; pictures stay as they are.
    pub fn fade(&mut self, alpha: f32) {
        match self {
            Item::Rect { color, .. }
            | Item::Line { color, .. }
            | Item::Glyphs { color, .. }
            | Item::Path { color, .. } => *color = faded(*color, alpha),
            Item::Rotated { items, .. } => items.iter_mut().for_each(|item| item.fade(alpha)),
            Item::Gradient { gradient, .. } => {
                for (_, color) in &mut gradient.stops {
                    *color = faded(*color, alpha);
                }
            }
            Item::Layer(layer) => layer.alpha *= alpha.clamp(0.0, 1.0),
            Item::Image { .. } | Item::ClippedImage { .. } | Item::Picture { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color(0xff0000ff);
    const BLUE: Color = Color(0x0000ffff);

    fn linear() -> Gradient {
        Gradient::new(
            GradientLine::Linear {
                from: Point::new(10.0, 0.0),
                to: Point::new(30.0, 0.0),
            },
            vec![(0.0, RED), (1.0, BLUE)],
        )
    }

    #[test]
    fn a_linear_gradient_mixes_along_its_line() {
        let mut g = linear();
        assert_eq!(g.place(Point::new(20.0, 99.0)), Some(0.5));
        assert_eq!(g.color(0.5), Some(Color(0x800080ff)));
        assert_eq!(g.place(Point::new(0.0, 0.0)), Some(0.0));
        g.extend = (false, true);
        assert_eq!(g.place(Point::new(0.0, 0.0)), None);
        assert_eq!(g.place(Point::new(50.0, 0.0)), Some(1.0));
        g.stops.clear();
        assert_eq!(g.color(0.5), None);
    }

    #[test]
    fn two_stops_at_one_place_make_an_edge() {
        let mut g = linear();
        g.stops = vec![(0.0, RED), (0.5, RED), (0.5, BLUE), (1.0, BLUE)];
        assert_eq!(g.color(0.49), Some(RED));
        assert_eq!(g.color(0.5), Some(BLUE));
    }

    #[test]
    fn a_radial_gradient_goes_by_distance() {
        let mut g = linear();
        let center = Point::new(5.0, 5.0);
        g.line = GradientLine::Radial {
            from: center,
            from_radius: 0.0,
            to: center,
            to_radius: 10.0,
        };
        assert_eq!(g.place(Point::new(5.0, 10.0)), Some(0.5));
        assert_eq!(g.place(Point::new(5.0, 25.0)), Some(1.0));
        g.extend.1 = false;
        assert_eq!(g.place(Point::new(5.0, 25.0)), None);
        // Two equal circles side by side: a band, nothing above it.
        g.line = GradientLine::Radial {
            from: Point::new(0.0, 0.0),
            from_radius: 1.0,
            to: Point::new(10.0, 0.0),
            to_radius: 1.0,
        };
        assert_eq!(g.place(Point::new(5.0, 3.0)), None);
        // The circle around (4, 0) is the last one through (5, 0).
        assert!((g.place(Point::new(5.0, 0.0)).unwrap() - 0.6).abs() < 1e-5);
    }

    #[test]
    fn scaling_reaches_into_layers() {
        let s = Scale {
            s: 2.0,
            dx: 1.0,
            dy: 0.0,
        };
        let layer = Item::Layer(Layer {
            clip: Some(rect_path(Rect::new(0.0, 0.0, 10.0, 10.0))),
            items: vec![
                Item::Gradient {
                    cmds: rect_path(Rect::new(0.0, 0.0, 40.0, 5.0)),
                    gradient: linear(),
                },
                Item::Picture {
                    media: "a".into(),
                    map: Affine([10.0, 0.0, 0.0, 20.0, 5.0, 5.0]),
                },
            ],
            ..Layer::default()
        });
        assert_eq!(layer.bounds(), Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
        let Item::Layer(big) = s.item(&layer) else {
            panic!()
        };
        assert_eq!(
            path_bounds(big.clip.as_deref().unwrap()),
            Some(Rect::new(1.0, 0.0, 20.0, 20.0))
        );
        let Item::Gradient { gradient, .. } = &big.items[0] else {
            panic!()
        };
        assert_eq!(
            gradient.line,
            GradientLine::Linear {
                from: Point::new(21.0, 0.0),
                to: Point::new(61.0, 0.0),
            }
        );
        assert_eq!(
            big.items[1].bounds(),
            Some(Rect::new(11.0, 10.0, 20.0, 40.0))
        );
    }

    #[test]
    fn plain_items_keep_what_can_be_shown() {
        let layer = Item::Layer(Layer {
            alpha: 0.5,
            items: vec![
                Item::Gradient {
                    cmds: rect_path(Rect::new(0.0, 0.0, 40.0, 5.0)),
                    gradient: linear(),
                },
                Item::Picture {
                    media: "a".into(),
                    map: Affine([0.0, 20.0, -10.0, 0.0, 10.0, 0.0]),
                },
            ],
            ..Layer::default()
        });
        let plain = layer.plain();
        assert!(matches!(&plain[0], Item::Path { color, .. } if color.0 == 0x80008080));
        assert_eq!(
            plain[1],
            Item::Image {
                rect: Rect::new(0.0, 0.0, 10.0, 20.0),
                media: "a".into()
            }
        );
    }
}
