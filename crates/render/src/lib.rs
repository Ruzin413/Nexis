//! Display list: what the engine hands to the UI shell. Plain data, no UI
//! dependency. Units are logical pixels, y grows downwards.

mod layer;
pub mod shape;

pub use layer::{Blend, Gradient, GradientLine, Layer, path_bounds, rect_path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 0xRRGGBBAA
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub font: FontId,
    pub id: u32,
    /// Offset from the run origin, which lies on the baseline.
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Rect {
        rect: Rect,
        color: Color,
    },
    Line {
        from: Point,
        to: Point,
        width: f32,
        color: Color,
    },
    Glyphs {
        origin: Point,
        size: f32,
        color: Color,
        glyphs: Vec<Glyph>,
    },
    /// A picture, by the key of its bytes in the document's media.
    Image {
        rect: Rect,
        media: String,
    },
    /// A picture stretched over `image` but shown only inside `clip`: a
    /// cropped picture.
    ClippedImage {
        clip: Rect,
        image: Rect,
        media: String,
    },
    /// An outline, filled (non-zero rule) or, with `stroke`, drawn as a
    /// line that wide.
    Path {
        cmds: Vec<PathCmd>,
        color: Color,
        stroke: Option<f32>,
    },
    /// `items` mirrored as asked, then turned clockwise by `degrees`, both
    /// about `center`.
    Rotated {
        center: Point,
        degrees: f32,
        flip_h: bool,
        flip_v: bool,
        items: Vec<Item>,
    },
    /// An outline (non-zero rule) filled with a gradient.
    Gradient {
        cmds: Vec<PathCmd>,
        gradient: Gradient,
    },
    /// A picture placed freely: `map` takes the unit square, with the top
    /// left corner of the picture at (0, 0) and the bottom right one at
    /// (1, 1), to where it is shown. So it can be turned or lean.
    Picture {
        media: String,
        map: Affine,
    },
    /// Items painted as one, cut by an outline, faded or blended.
    Layer(Layer),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Point { x, y }
    }
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
}

/// Scales by `s` about the origin, then moves by `(dx, dy)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub s: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Scale {
    pub fn point(&self, p: Point) -> Point {
        Point {
            x: p.x * self.s + self.dx,
            y: p.y * self.s + self.dy,
        }
    }

    pub fn rect(&self, r: Rect) -> Rect {
        Rect {
            x: r.x * self.s + self.dx,
            y: r.y * self.s + self.dy,
            w: r.w * self.s,
            h: r.h * self.s,
        }
    }

    fn cmd(&self, c: &PathCmd) -> PathCmd {
        match *c {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(self.point(p)),
            PathCmd::LineTo(p) => PathCmd::LineTo(self.point(p)),
            PathCmd::QuadTo(a, p) => PathCmd::QuadTo(self.point(a), self.point(p)),
            PathCmd::CubicTo(a, b, p) => {
                PathCmd::CubicTo(self.point(a), self.point(b), self.point(p))
            }
            PathCmd::Close => PathCmd::Close,
        }
    }

    /// `item` scaled and moved; glyph offsets, sizes and strokes scale too.
    pub fn item(&self, item: &Item) -> Item {
        match item {
            Item::Rect { rect, color } => Item::Rect {
                rect: self.rect(*rect),
                color: *color,
            },
            Item::Line {
                from,
                to,
                width,
                color,
            } => Item::Line {
                from: self.point(*from),
                to: self.point(*to),
                width: width * self.s,
                color: *color,
            },
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => Item::Glyphs {
                origin: self.point(*origin),
                size: size * self.s,
                color: *color,
                glyphs: glyphs
                    .iter()
                    .map(|g| Glyph {
                        x: g.x * self.s,
                        y: g.y * self.s,
                        ..*g
                    })
                    .collect(),
            },
            Item::Image { rect, media } => Item::Image {
                rect: self.rect(*rect),
                media: media.clone(),
            },
            Item::ClippedImage { clip, image, media } => Item::ClippedImage {
                clip: self.rect(*clip),
                image: self.rect(*image),
                media: media.clone(),
            },
            Item::Path {
                cmds,
                color,
                stroke,
            } => Item::Path {
                cmds: cmds.iter().map(|c| self.cmd(c)).collect(),
                color: *color,
                stroke: stroke.map(|w| w * self.s),
            },
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => Item::Rotated {
                center: self.point(*center),
                degrees: *degrees,
                flip_h: *flip_h,
                flip_v: *flip_v,
                items: self.items(items),
            },
            Item::Gradient { cmds, gradient } => Item::Gradient {
                cmds: cmds.iter().map(|c| self.cmd(c)).collect(),
                gradient: gradient.map(&Affine::from(*self)),
            },
            Item::Picture { media, map } => Item::Picture {
                media: media.clone(),
                map: Affine::from(*self).then(map),
            },
            Item::Layer(layer) => Item::Layer(Layer {
                clip: layer
                    .clip
                    .as_ref()
                    .map(|cmds| cmds.iter().map(|c| self.cmd(c)).collect()),
                alpha: layer.alpha,
                blend: layer.blend,
                items: self.items(&layer.items),
            }),
        }
    }

    pub fn items(&self, items: &[Item]) -> Vec<Item> {
        items.iter().map(|i| self.item(i)).collect()
    }
}

/// A 2D affine map: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// The map an [`Item::Rotated`] applies.
    pub fn rotation(center: Point, degrees: f32, flip_h: bool, flip_v: bool) -> Affine {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let sx = if flip_h { -1.0 } else { 1.0 };
        let sy = if flip_v { -1.0 } else { 1.0 };
        // Mirror, then rotate, both about the centre.
        let (a, b, c, d) = (cos * sx, sin * sx, -sin * sy, cos * sy);
        let e = center.x - (a * center.x + c * center.y);
        let f = center.y - (b * center.x + d * center.y);
        Affine([a, b, c, d, e, f])
    }

    /// `self` after `inner`: applies `inner` first.
    pub fn then(&self, inner: &Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = inner.0;
        Affine([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }

    pub fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * p.x + c * p.y + e,
            y: b * p.x + d * p.y + f,
        }
    }

    /// The inverse map, if there is one.
    pub fn invert(&self) -> Option<Affine> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            return None;
        }
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Some(Affine([
            ia,
            ib,
            ic,
            id,
            -(ia * e + ic * f),
            -(ib * e + id * f),
        ]))
    }
}

/// Glyph outline, already scaled to the requested size, y down, origin on the
/// baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(Point),
    LineTo(Point),
    QuadTo(Point, Point),
    CubicTo(Point, Point, Point),
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4
    }

    #[test]
    fn rotation_turns_clockwise_about_the_centre() {
        let r = Affine::rotation(Point::new(10.0, 10.0), 90.0, false, false);
        // y grows downwards, so clockwise takes the right side to the bottom.
        assert!(close(
            r.apply(Point::new(20.0, 10.0)),
            Point::new(10.0, 20.0)
        ));
        assert!(close(
            r.apply(Point::new(10.0, 10.0)),
            Point::new(10.0, 10.0)
        ));
        let back = r.invert().unwrap();
        assert!(close(
            back.apply(Point::new(10.0, 20.0)),
            Point::new(20.0, 10.0)
        ));
    }

    #[test]
    fn flips_mirror_before_turning() {
        let f = Affine::rotation(Point::new(0.0, 0.0), 0.0, true, false);
        assert!(close(f.apply(Point::new(3.0, 4.0)), Point::new(-3.0, 4.0)));
        let g = Affine::rotation(Point::new(0.0, 0.0), 90.0, true, false);
        // Mirrored to (-1, 0), then turned to (0, -1).
        assert!(close(g.apply(Point::new(1.0, 0.0)), Point::new(0.0, -1.0)));
    }

    #[test]
    fn composition_applies_the_inner_map_first() {
        let r = Affine::rotation(Point::new(0.0, 0.0), 90.0, false, false);
        let m = Affine([1.0, 0.0, 0.0, 1.0, 5.0, 0.0]);
        // Move then turn: (1,0) -> (6,0) -> (0,6).
        assert!(close(
            r.then(&m).apply(Point::new(1.0, 0.0)),
            Point::new(0.0, 6.0)
        ));
    }

    #[test]
    fn scaling_scales_glyphs_and_strokes() {
        let s = Scale {
            s: 0.5,
            dx: 10.0,
            dy: 20.0,
        };
        let item = Item::Glyphs {
            origin: Point::new(100.0, 40.0),
            size: 24.0,
            color: Color(0xff),
            glyphs: vec![Glyph {
                font: FontId(1),
                id: 3,
                x: 8.0,
                y: 0.0,
            }],
        };
        let Item::Glyphs {
            origin,
            size,
            glyphs,
            ..
        } = s.item(&item)
        else {
            panic!()
        };
        assert_eq!(origin, Point::new(60.0, 40.0));
        assert_eq!(size, 12.0);
        assert_eq!(glyphs[0].x, 4.0);
        let Item::Path { stroke, .. } = s.item(&Item::Path {
            cmds: vec![],
            color: Color(0xff),
            stroke: Some(2.0),
        }) else {
            panic!()
        };
        assert_eq!(stroke, Some(1.0));
    }
}
