//! Something between two items, colors and fills.

use ed_render::{Affine, Color, Gradient, GradientLine, Item, Layer, PathCmd, Point, Rect};

use super::path::{between, same_steps};

/// Nearer than this is the same place.
const NEAR: f32 = 0.02;

pub fn lerp(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

pub fn point(a: Point, b: Point, p: f32) -> Point {
    Point::new(lerp(a.x, b.x, p), lerp(a.y, b.y, p))
}

pub fn rect(a: Rect, b: Rect, p: f32) -> Rect {
    Rect::new(
        lerp(a.x, b.x, p),
        lerp(a.y, b.y, p),
        lerp(a.w, b.w, p),
        lerp(a.h, b.h, p),
    )
}

pub fn color(a: Color, b: Color, p: f32) -> Color {
    let part = |shift: u32| {
        let of = |c: Color| ((c.0 >> shift) & 255) as f32;
        (lerp(of(a), of(b), p).round() as u32) << shift
    };
    Color(part(24) | part(16) | part(8) | part(0))
}

pub fn faded(c: Color, k: f32) -> Color {
    color(Color(c.0 & !0xFF), c, k)
}

/// The box around everything items paint, if they paint anything.
pub fn bounds(items: &[Item]) -> Option<Rect> {
    let mut sides: Option<[f32; 4]> = None;
    for r in items.iter().filter_map(Item::bounds) {
        let (x, y) = (r.x + r.w, r.y + r.h);
        if ![r.x, r.y, x, y].iter().all(|v| v.is_finite()) {
            continue;
        }
        let [a, b, c, d] = sides.unwrap_or([r.x, r.y, x, y]);
        sides = Some([a.min(r.x), b.min(r.y), c.max(x), d.max(y)]);
    }
    let [a, b, c, d] = sides?;
    (c > a && d > b).then(|| Rect::new(a, b, c - a, d - b))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < NEAR
}

/// Whether the items look alike, those of `b` moved by this much.
pub fn near_items(a: &[Item], b: &[Item], dx: f32, dy: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near_item(a, b, dx, dy))
}

fn near_item(a: &Item, b: &Item, dx: f32, dy: f32) -> bool {
    let at = |a: Point, b: Point| near(a.x + dx, b.x) && near(a.y + dy, b.y);
    let boxes = |a: &Rect, b: &Rect| {
        at(Point::new(a.x, a.y), Point::new(b.x, b.y)) && near(a.w, b.w) && near(a.h, b.h)
    };
    let steps = |a: &[PathCmd], b: &[PathCmd]| {
        same_steps(a, b) && a.iter().zip(b).all(|(a, b)| near_step(a, b, &at))
    };
    match (a, b) {
        (Item::Rect { rect: r, color: c }, Item::Rect { rect: s, color: d }) => {
            c == d && boxes(r, s)
        }
        (
            Item::Line {
                from: f,
                to: t,
                width: w,
                color: c,
            },
            Item::Line {
                from: g,
                to: u,
                width: x,
                color: d,
            },
        ) => c == d && near(*w, *x) && at(*f, *g) && at(*t, *u),
        (
            Item::Glyphs {
                origin: o,
                size: s,
                color: c,
                glyphs: g,
            },
            Item::Glyphs {
                origin: p,
                size: t,
                color: d,
                glyphs: h,
            },
        ) => {
            c == d
                && near(*s, *t)
                && g.len() == h.len()
                && g.iter().zip(h).all(|(g, h)| {
                    let (x, y) = (Point::new(o.x + g.x, o.y + g.y), (p.x + h.x, p.y + h.y));
                    g.font == h.font && g.id == h.id && at(x, Point::new(y.0, y.1))
                })
        }
        (Item::Image { rect: r, media: m }, Item::Image { rect: s, media: n }) => {
            m == n && boxes(r, s)
        }
        (
            Item::ClippedImage {
                clip: c,
                image: i,
                media: m,
            },
            Item::ClippedImage {
                clip: d,
                image: j,
                media: n,
            },
        ) => m == n && boxes(c, d) && boxes(i, j),
        (
            Item::Path {
                cmds: a,
                color: c,
                stroke: s,
            },
            Item::Path {
                cmds: b,
                color: d,
                stroke: t,
            },
        ) => c == d && s == t && steps(a, b),
        (
            Item::Rotated {
                center: c,
                degrees: d,
                flip_h: h,
                flip_v: v,
                items: a,
            },
            Item::Rotated {
                center: e,
                degrees: f,
                flip_h: i,
                flip_v: w,
                items: b,
            },
        ) => {
            // Inside they are not turned yet, but moved as far.
            at(*c, *e) && near(*d, *f) && h == i && v == w && near_items(a, b, dx, dy)
        }
        (
            Item::Gradient {
                cmds: a,
                gradient: g,
            },
            Item::Gradient {
                cmds: b,
                gradient: h,
            },
        ) => {
            let line = match (g.line, h.line) {
                (
                    GradientLine::Linear { from: a, to: b },
                    GradientLine::Linear { from: c, to: d },
                ) => at(a, c) && at(b, d),
                (
                    GradientLine::Radial {
                        from: a,
                        from_radius: r,
                        to: b,
                        to_radius: s,
                    },
                    GradientLine::Radial {
                        from: c,
                        from_radius: t,
                        to: d,
                        to_radius: u,
                    },
                ) => at(a, c) && at(b, d) && near(r, t) && near(s, u),
                _ => false,
            };
            line && g.stops == h.stops && g.extend == h.extend && steps(a, b)
        }
        (Item::Picture { media: m, map: a }, Item::Picture { media: n, map: b }) => {
            let e = |m: &Affine| Point::new(m.0[4], m.0[5]);
            let same = (0..4).all(|i| near(a.0[i], b.0[i]));
            m == n && same && at(e(a), e(b))
        }
        (Item::Layer(a), Item::Layer(b)) => {
            let clip = match (&a.clip, &b.clip) {
                (Some(a), Some(b)) => steps(a, b),
                (None, None) => true,
                _ => false,
            };
            clip && a.alpha == b.alpha
                && a.blend == b.blend
                && near_items(&a.items, &b.items, dx, dy)
        }
        _ => false,
    }
}

/// Whether two outlines are nowhere further apart than this.
pub fn near_steps(a: &[PathCmd], b: &[PathCmd], by: f32) -> bool {
    let at = |a: Point, b: Point| (a.x - b.x).abs() <= by && (a.y - b.y).abs() <= by;
    same_steps(a, b) && a.iter().zip(b).all(|(a, b)| near_step(a, b, &at))
}

fn near_step(a: &PathCmd, b: &PathCmd, at: &impl Fn(Point, Point) -> bool) -> bool {
    match (a, b) {
        (PathCmd::MoveTo(a), PathCmd::MoveTo(b)) | (PathCmd::LineTo(a), PathCmd::LineTo(b)) => {
            at(*a, *b)
        }
        (PathCmd::QuadTo(a, p), PathCmd::QuadTo(b, q)) => at(*a, *b) && at(*p, *q),
        (PathCmd::CubicTo(a, c, p), PathCmd::CubicTo(b, d, q)) => {
            at(*a, *b) && at(*c, *d) && at(*p, *q)
        }
        (PathCmd::Close, PathCmd::Close) => true,
        _ => false,
    }
}

fn steps(a: &[PathCmd], b: &[PathCmd], p: f32) -> Option<Vec<PathCmd>> {
    same_steps(a, b).then(|| a.iter().zip(b).map(|(a, b)| between(a, b, p)).collect())
}

/// `p` of the way from one item to one like it; `None` if they are not alike.
pub fn blended(a: &Item, b: &Item, p: f32) -> Option<Item> {
    Some(match (a, b) {
        (Item::Rect { rect: r, color: c }, Item::Rect { rect: s, color: d }) => Item::Rect {
            rect: rect(*r, *s, p),
            color: color(*c, *d, p),
        },
        (
            Item::Line {
                from: f,
                to: t,
                width: w,
                color: c,
            },
            Item::Line {
                from: g,
                to: u,
                width: x,
                color: d,
            },
        ) => Item::Line {
            from: point(*f, *g, p),
            to: point(*t, *u, p),
            width: lerp(*w, *x, p),
            color: color(*c, *d, p),
        },
        (Item::Image { rect: r, media: m }, Item::Image { rect: s, media: n }) if m == n => {
            Item::Image {
                rect: rect(*r, *s, p),
                media: m.clone(),
            }
        }
        (
            Item::ClippedImage {
                clip: c,
                image: i,
                media: m,
            },
            Item::ClippedImage {
                clip: d,
                image: j,
                media: n,
            },
        ) if m == n => Item::ClippedImage {
            clip: rect(*c, *d, p),
            image: rect(*i, *j, p),
            media: m.clone(),
        },
        (
            Item::Path {
                cmds: a,
                color: c,
                stroke: s,
            },
            Item::Path {
                cmds: b,
                color: d,
                stroke: t,
            },
        ) => Item::Path {
            cmds: steps(a, b, p)?,
            color: color(*c, *d, p),
            stroke: match (s, t) {
                (Some(s), Some(t)) => Some(lerp(*s, *t, p)),
                (None, None) => None,
                _ => return None,
            },
        },
        (
            Item::Gradient {
                cmds: a,
                gradient: g,
            },
            Item::Gradient {
                cmds: b,
                gradient: h,
            },
        ) => Item::Gradient {
            cmds: steps(a, b, p)?,
            gradient: gradients(g, h, p)?,
        },
        (Item::Picture { media: m, map: a }, Item::Picture { media: n, map: b }) if m == n => {
            Item::Picture {
                media: m.clone(),
                map: Affine(std::array::from_fn(|i| lerp(a.0[i], b.0[i], p))),
            }
        }
        (Item::Layer(a), Item::Layer(b)) if a.blend == b.blend => Item::Layer(Layer {
            clip: match (&a.clip, &b.clip) {
                (Some(a), Some(b)) => Some(steps(a, b, p)?),
                (None, None) => None,
                _ => return None,
            },
            alpha: lerp(a.alpha, b.alpha, p),
            blend: a.blend,
            items: {
                if a.items.len() != b.items.len() {
                    return None;
                }
                let both = a.items.iter().zip(&b.items);
                both.map(|(a, b)| blended(a, b, p)).collect::<Option<_>>()?
            },
        }),
        _ => return None,
    })
}

fn stop_at(stops: &[(f32, Color)], t: f32) -> Color {
    let i = stops.partition_point(|s| s.0 <= t);
    match (i.checked_sub(1).and_then(|i| stops.get(i)), stops.get(i)) {
        (Some(a), Some(b)) if b.0 > a.0 => color(a.1, b.1, (t - a.0) / (b.0 - a.0)),
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => Color(0),
    }
}

fn gradients(a: &Gradient, b: &Gradient, p: f32) -> Option<Gradient> {
    let line = match (a.line, b.line) {
        (GradientLine::Linear { from: a, to: b }, GradientLine::Linear { from: c, to: d }) => {
            GradientLine::Linear {
                from: point(a, c, p),
                to: point(b, d, p),
            }
        }
        (
            GradientLine::Radial {
                from: a,
                from_radius: r,
                to: b,
                to_radius: s,
            },
            GradientLine::Radial {
                from: c,
                from_radius: t,
                to: d,
                to_radius: u,
            },
        ) => GradientLine::Radial {
            from: point(a, c, p),
            from_radius: lerp(r, t, p),
            to: point(b, d, p),
            to_radius: lerp(s, u, p),
        },
        _ => return None,
    };
    let stops = if a.stops.len() == b.stops.len() && a.stops.iter().zip(&b.stops).all(at_one) {
        let both = a.stops.iter().zip(&b.stops);
        both.map(|(a, b)| (a.0, color(a.1, b.1, p))).collect()
    } else {
        let mut places: Vec<f32> = a.stops.iter().chain(&b.stops).map(|s| s.0).collect();
        places.sort_by(f32::total_cmp);
        places.dedup();
        let one = |t: f32| (t, color(stop_at(&a.stops, t), stop_at(&b.stops, t), p));
        places.into_iter().map(one).collect()
    };
    Some(Gradient {
        line,
        stops,
        extend: (a.extend.0 || b.extend.0, a.extend.1 || b.extend.1),
    })
}

fn at_one((a, b): (&(f32, Color), &(f32, Color))) -> bool {
    a.0 == b.0
}

/// What an outline is filled with.
#[derive(Clone, Debug)]
pub enum Ink {
    Plain(Color),
    Gradient(Gradient),
}

impl Ink {
    /// The same, not to be seen.
    pub fn clear(&self) -> Ink {
        let none = |c: Color| Color(c.0 & !0xFF);
        match self {
            Ink::Plain(c) => Ink::Plain(none(*c)),
            Ink::Gradient(g) => {
                let mut g = g.clone();
                g.stops.iter_mut().for_each(|s| s.1 = none(s.1));
                Ink::Gradient(g)
            }
        }
    }

    pub fn is_opaque(&self) -> bool {
        match self {
            Ink::Plain(c) => c.0 & 0xFF == 0xFF,
            Ink::Gradient(g) => g.stops.iter().all(|s| s.1.0 & 0xFF == 0xFF),
        }
    }

    /// As a gradient that goes as `like` does.
    fn along(&self, like: &Gradient) -> Gradient {
        match self {
            Ink::Gradient(g) => g.clone(),
            Ink::Plain(c) => Gradient {
                line: like.line,
                stops: like.stops.iter().map(|s| (s.0, *c)).collect(),
                extend: (true, true),
            },
        }
    }
}

/// The fill an item is; `None` for pictures and other fills.
pub fn ink(item: &Item) -> Option<Ink> {
    match item {
        Item::Rect { color, .. }
        | Item::Path {
            color,
            stroke: None,
            ..
        } => Some(Ink::Plain(*color)),
        Item::Gradient { gradient, .. } => Some(Ink::Gradient(gradient.clone())),
        _ => None,
    }
}

/// Whether one can become the other.
pub fn inks_fit(a: &Ink, b: &Ink) -> bool {
    match (a, b) {
        (Ink::Gradient(a), Ink::Gradient(b)) => gradients(a, b, 0.5).is_some(),
        _ => true,
    }
}

/// An outline filled with something between two fills. `to` says where the
/// points of the shape are.
pub fn filled(
    a: &Ink,
    b: &Ink,
    p: f32,
    cmds: &[PathCmd],
    to: &impl Fn(Point) -> Point,
) -> Option<Item> {
    let mut gradient = match (a, b) {
        (Ink::Plain(a), Ink::Plain(b)) => {
            let color = color(*a, *b, p);
            return (color.0 & 0xFF > 0).then(|| Item::Path {
                cmds: cmds.to_vec(),
                color,
                stroke: None,
            });
        }
        (Ink::Gradient(a), b) => gradients(a, &b.along(a), p)?,
        (a, Ink::Gradient(b)) => gradients(&a.along(b), b, p)?,
    };
    match &mut gradient.line {
        GradientLine::Linear { from, to: end } | GradientLine::Radial { from, to: end, .. } => {
            (*from, *end) = (to(*from), to(*end));
        }
    }
    Some(Item::Gradient {
        cmds: cmds.to_vec(),
        gradient,
    })
}

/// An item as `map` puts it. Its text has to be outlines.
pub fn mapped(item: &Item, map: &Affine) -> Item {
    let [a, b, c, d, ..] = map.0;
    let s = (a * d - b * c).abs().sqrt();
    let upright = b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0;
    let path = |cmds: &[PathCmd]| -> Vec<PathCmd> {
        cmds.iter().map(|c| c.map(|p| map.apply(p))).collect()
    };
    let boxed = |r: &Rect| {
        let p = map.apply(Point::new(r.x, r.y));
        Rect::new(p.x, p.y, r.w * a, r.h * d)
    };
    let on = |r: &Rect| map.then(&Affine([r.w, 0.0, 0.0, r.h, r.x, r.y]));
    let all = |items: &[Item], map: &Affine| items.iter().map(|i| mapped(i, map)).collect();
    match item {
        Item::Rect { rect, color } if upright => Item::Rect {
            rect: boxed(rect),
            color: *color,
        },
        Item::Rect { rect, color } => Item::Path {
            cmds: path(&ed_render::rect_path(*rect)),
            color: *color,
            stroke: None,
        },
        Item::Line {
            from,
            to,
            width,
            color,
        } => Item::Line {
            from: map.apply(*from),
            to: map.apply(*to),
            width: width * s,
            color: *color,
        },
        Item::Glyphs {
            origin,
            size,
            color,
            glyphs,
        } => Item::Glyphs {
            origin: map.apply(*origin),
            size: size * s,
            color: *color,
            glyphs: glyphs.clone(),
        },
        Item::Image { rect, media } => Item::Picture {
            media: media.clone(),
            map: on(rect),
        },
        Item::ClippedImage { clip, image, media } if upright => Item::ClippedImage {
            clip: boxed(clip),
            image: boxed(image),
            media: media.clone(),
        },
        Item::ClippedImage { clip, image, media } => Item::Layer(Layer {
            clip: Some(path(&ed_render::rect_path(*clip))),
            items: vec![Item::Picture {
                media: media.clone(),
                map: on(image),
            }],
            ..Layer::default()
        }),
        Item::Path {
            cmds,
            color,
            stroke,
        } => Item::Path {
            cmds: path(cmds),
            color: *color,
            stroke: stroke.map(|w| w * s),
        },
        Item::Rotated {
            center,
            degrees,
            flip_h,
            flip_v,
            items,
        } => {
            let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
            Item::Layer(Layer {
                items: all(items, &map.then(&turn)),
                ..Layer::default()
            })
        }
        Item::Gradient { cmds, gradient } => Item::Gradient {
            cmds: path(cmds),
            gradient: gradient.map(map),
        },
        Item::Picture { media, map: own } => Item::Picture {
            media: media.clone(),
            map: map.then(own),
        },
        Item::Layer(layer) => Item::Layer(Layer {
            clip: layer.clip.as_deref().map(path),
            alpha: layer.alpha,
            blend: layer.blend,
            items: all(&layer.items, map),
        }),
    }
}
