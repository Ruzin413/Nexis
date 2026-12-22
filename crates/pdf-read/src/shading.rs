//! Shadings (PDF 32000-1, 8.7.4.5): gradients where the display list has
//! them, pixels for the others.

use std::cell::OnceCell;

use ed_render::{Color, Gradient, GradientLine};

use crate::color::ColorSpace;
use crate::document::{Document, Rect};
use crate::function::Function;
use crate::image::Bitmap;
use crate::matrix::{IDENTITY, Matrix, Point, apply, invert, multiply};
use crate::object::Object;
use crate::resources::Resources;

const MAX_DATA: usize = 32 << 20;
const MAX_TRIANGLES: usize = 400_000;
/// Places at which the colours of a gradient are looked up.
const SAMPLES: usize = 256;

pub struct Shading {
    kind: Kind,
    space: ColorSpace,
    function: Option<Function>,
    /// Shows where the shading does not, if it is used as a pattern.
    pub background: Option<[f64; 3]>,
    pub bounds: Option<Rect>,
    stops: OnceCell<Vec<(f32, [f64; 3])>>,
}

enum Kind {
    /// A gradient between two points or, with radii, two circles.
    Between {
        from: [f64; 3],
        to: [f64; 3],
        round: bool,
        domain: [f64; 2],
        extend: (bool, bool),
    },
    /// The function gives the colour of each point.
    Plane { domain: [f64; 4], matrix: Matrix },
    Mesh {
        triangles: Vec<[Vertex; 3]>,
        domain: [f64; 2],
    },
}

/// The colour is red, green and blue or, if there is a function, its input
/// and nothing more.
#[derive(Clone, Copy, Default)]
struct Vertex {
    at: Point,
    color: [f64; 3],
}

impl Shading {
    pub fn load(document: &Document, resources: &Resources, object: &Object) -> Option<Self> {
        let object = document.resolve(object).ok()?;
        let dict = object.as_dict()?;
        let get = |key: &str| document.lookup(dict, key).unwrap_or(Object::Null);
        let numbers = |key: &str, count: usize| document.numbers_of(&get(key), count);
        let space = ColorSpace::load(document, resources, dict.get("ColorSpace")?)?;
        if matches!(space, ColorSpace::Pattern(_)) {
            return None;
        }
        let function = dict.get("Function");
        let function = function.and_then(|function| Function::load(document, function));
        let domain = || {
            let domain = numbers("Domain", 2).and_then(|v| v.try_into().ok());
            domain.unwrap_or([0.0, 1.0])
        };
        let kind = match get("ShadingType").as_int()? {
            1 => Kind::Plane {
                domain: numbers("Domain", 4)
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or([0.0, 1.0, 0.0, 1.0]),
                matrix: numbers("Matrix", 6)
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or(IDENTITY),
            },
            kind @ (2 | 3) => {
                let round = kind == 3;
                let (from, to) = if round {
                    let [a, b, c, d, e, f] = numbers("Coords", 6)?.try_into().ok()?;
                    ([a, b, f64::max(c, 0.0)], [d, e, f64::max(f, 0.0)])
                } else {
                    let [a, b, c, d] = numbers("Coords", 4)?.try_into().ok()?;
                    ([a, b, 0.0], [c, d, 0.0])
                };
                let extend = get("Extend");
                let extend = extend.as_array().unwrap_or_default();
                let extend = |index: usize| {
                    let value = extend.get(index).map(|value| document.resolve(value));
                    value == Some(Ok(Object::Bool(true)))
                };
                Kind::Between {
                    from,
                    to,
                    round,
                    domain: domain(),
                    extend: (extend(0), extend(1)),
                }
            }
            kind @ 4..=7 => {
                let int = |key: &str| get(key).as_int();
                let mut reader = MeshReader {
                    bits: Bits {
                        data: document
                            .decode_data(object.as_stream()?, MAX_DATA, 0)
                            .ok()?,
                        at: 0,
                    },
                    coordinate: int("BitsPerCoordinate").filter(|bits| (1..=32).contains(bits))?
                        as usize,
                    component: int("BitsPerComponent").filter(|bits| (1..=16).contains(bits))?
                        as usize,
                    flag: int("BitsPerFlag").unwrap_or(8).clamp(0, 8) as usize,
                    decode: {
                        let decode = get("Decode");
                        let count = decode.as_array()?.len().min(80);
                        document.numbers_of(&decode, count)?.as_chunks().0.to_vec()
                    },
                    space: function.is_none().then_some(&space),
                };
                let parts = match reader.space {
                    Some(space) => space.components(),
                    None => 1,
                };
                if reader.decode.len() < parts + 2 {
                    return None;
                }
                let triangles = match kind {
                    4 => reader.free(),
                    5 => reader.lattice(int("VerticesPerRow").filter(|n| *n >= 2)? as usize),
                    _ => reader.patches(kind == 7),
                };
                Kind::Mesh {
                    triangles,
                    domain: domain(),
                }
            }
            _ => return None,
        };
        if function.is_none() && !matches!(kind, Kind::Mesh { .. }) {
            return None;
        }
        let background = numbers("Background", space.components());
        Some(Self {
            background: background.map(|values| space.rgb(&values)),
            bounds: document.rect(&get("BBox")),
            kind,
            space,
            function,
            stops: OnceCell::new(),
        })
    }

    fn color(&self, input: &[f64]) -> [f64; 3] {
        let values = self.function.as_ref().map(|function| function.eval(input));
        self.space.rgb(values.as_deref().unwrap_or(input))
    }

    /// The colours from the start of the domain (0) to its end (1), leaving
    /// out those that lie on a line between their neighbours.
    fn stops(&self, [low, high]: [f64; 2]) -> &[(f32, [f64; 3])] {
        self.stops.get_or_init(|| {
            let mut places: Vec<f64> = (0..=SAMPLES).map(|i| i as f64 / SAMPLES as f64).collect();
            if let Some(function) = &self.function {
                // The colour may jump at these.
                for bound in function.breaks().into_iter().take(SAMPLES) {
                    let at = (bound - low) / (high - low);
                    if at > 0.0 && at < 1.0 {
                        places.extend([at - 1e-6, at]);
                    }
                }
                places.sort_by(f64::total_cmp);
            }
            let all: Vec<(f64, [f64; 3])> = places
                .into_iter()
                .map(|place| (place, self.color(&[low + (high - low) * place])))
                .collect();
            let mut out = vec![0];
            let mut from = 0;
            while from + 1 < all.len() {
                let mut to = from + 1;
                while to + 1 < all.len() && is_line(&all[from..=to + 1]) {
                    to += 1;
                }
                out.push(to);
                from = to;
            }
            let out = out.into_iter().map(|index| all[index]);
            out.map(|(place, color)| (place as f32, color)).collect()
        })
    }

    /// The shading as a gradient, if it stays one under `matrix`.
    pub fn gradient(&self, matrix: Matrix, alpha: f64) -> Option<Gradient> {
        let Kind::Between {
            from,
            to,
            round,
            domain,
            extend,
        } = &self.kind
        else {
            return None;
        };
        let at = |p: &[f64; 3]| apply(matrix, p[0], p[1]);
        let point = |p: Point| ed_render::Point::new(p[0] as f32, p[1] as f32);
        let [a, b, c, d, ..] = matrix;
        let line = if *round {
            let scale = (a * d - b * c).abs().sqrt();
            let uneven = (a * a + b * b - c * c - d * d).abs() + (a * c + b * d).abs();
            if uneven > 1e-3 * scale * scale {
                return None;
            }
            GradientLine::Radial {
                from: point(at(from)),
                from_radius: (from[2] * scale) as f32,
                to: point(at(to)),
                to_radius: (to[2] * scale) as f32,
            }
        } else {
            // Lines of one colour stay lines under any matrix, but no longer
            // need to be square to the one from start to end.
            let (start, side) = (at(from), [from[1] - to[1], to[0] - from[0]]);
            let end = at(to);
            let side = [side[0] * a + side[1] * c, side[0] * b + side[1] * d];
            let square = side[0] * side[0] + side[1] * side[1];
            let along = [end[0] - start[0], end[1] - start[1]];
            let part = (along[0] * side[0] + along[1] * side[1]) / square;
            let part = if part.is_finite() { part } else { 0.0 };
            GradientLine::Linear {
                from: point(start),
                to: point([end[0] - side[0] * part, end[1] - side[1] * part]),
            }
        };
        let stops = self.stops(*domain).iter();
        Some(Gradient {
            line,
            stops: stops
                .map(|(place, rgb)| (*place, color(*rgb, alpha)))
                .collect(),
            extend: *extend,
        })
    }

    /// Whether the picture of the shading may be coarser than the page.
    pub fn is_smooth(&self) -> bool {
        matches!(self.kind, Kind::Plane { .. })
    }

    /// The shading as pixels. `matrix` takes it to those of the picture.
    pub fn pixels(
        &self,
        matrix: Matrix,
        width: usize,
        height: usize,
        work: &mut usize,
    ) -> Bitmap {
        let mut pixels = vec![0; width * height * 4];
        let bytes = |rgb: [f64; 3]| {
            let [r, g, b] = rgb.map(|v| (v * 255.0 + 0.5) as u8);
            [r, g, b, 255]
        };
        let out = pixels.as_chunks_mut::<4>().0;
        match &self.kind {
            Kind::Between { .. } => {
                let (Some(gradient), Some(back)) = (self.gradient(IDENTITY, 1.0), invert(matrix))
                else {
                    return empty(width, height);
                };
                for (index, out) in out.iter_mut().enumerate() {
                    let (x, y) = (index % width, index / width);
                    let [x, y] = apply(back, x as f64 + 0.5, y as f64 + 0.5);
                    let place = gradient.place(ed_render::Point::new(x as f32, y as f32));
                    if let Some(color) = place.and_then(|place| gradient.color(place)) {
                        *out = color.0.to_be_bytes();
                    }
                }
            }
            Kind::Plane {
                domain,
                matrix: own,
            } => {
                let Some(back) = invert(multiply(*own, matrix)) else {
                    return empty(width, height);
                };
                for (index, out) in out.iter_mut().enumerate() {
                    let (x, y) = (index % width, index / width);
                    let [x, y] = apply(back, x as f64 + 0.5, y as f64 + 0.5);
                    if x >= domain[0] && x <= domain[1] && y >= domain[2] && y <= domain[3] {
                        *out = bytes(self.color(&[x, y]));
                    }
                }
            }
            Kind::Mesh { triangles, domain } => {
                let table: Option<Vec<[u8; 4]>> = self.function.as_ref().map(|_| {
                    let places = (0..=SAMPLES).map(|i| i as f64 / SAMPLES as f64);
                    let place = |t: f64| domain[0] + (domain[1] - domain[0]) * t;
                    places.map(|t| bytes(self.color(&[place(t)]))).collect()
                });
                let color = |value: [f64; 3]| match &table {
                    Some(table) => {
                        let place = (value[0] - domain[0]) / (domain[1] - domain[0]);
                        table[(place.clamp(0.0, 1.0) * SAMPLES as f64 + 0.5) as usize]
                    }
                    None => bytes(value),
                };
                for triangle in triangles {
                    if *work == 0 {
                        break;
                    }
                    let corners = triangle.map(|v| Vertex {
                        at: apply(matrix, v.at[0], v.at[1]),
                        ..v
                    });
                    let visited = paint_triangle(&corners, width, height, |index, value| {
                        out[index] = color(value);
                    });
                    *work = work.saturating_sub(visited);
                }
            }
        }
        Bitmap {
            width,
            height,
            pixels,
        }
    }
}

fn empty(width: usize, height: usize) -> Bitmap {
    Bitmap {
        width,
        height,
        pixels: vec![0; width * height * 4],
    }
}

pub fn color(rgb: [f64; 3], alpha: f64) -> Color {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    Color(byte(rgb[0]) << 24 | byte(rgb[1]) << 16 | byte(rgb[2]) << 8 | byte(alpha))
}

/// Whether the colours between the first and the last are what mixing these
/// two gives, as far as one can see.
fn is_line(all: &[(f64, [f64; 3])]) -> bool {
    let (Some((start, a)), Some((end, b))) = (all.first(), all.last()) else {
        return true;
    };
    all.iter().all(|(at, color)| {
        let t = (at - start) / (end - start).max(1e-12);
        (0..3).all(|c| (a[c] + (b[c] - a[c]) * t - color[c]).abs() < 0.003)
    })
}

/// Calls `put` with the index and the mixed colour of each pixel whose
/// middle is inside. Gives the number of pixels looked at.
fn paint_triangle(
    corners: &[Vertex; 3],
    width: usize,
    height: usize,
    mut put: impl FnMut(usize, [f64; 3]),
) -> usize {
    let [a, b, c] = corners.map(|v| v.at);
    let whole = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if whole == 0.0 || !whole.is_finite() {
        return 1;
    }
    let range = |i: usize, size: usize| {
        let low = a[i].min(b[i]).min(c[i]) - 0.5;
        let high = a[i].max(b[i]).max(c[i]) + 0.5;
        let place = |v: f64| v.clamp(0.0, size as f64) as usize;
        place(low.floor())..place(high.ceil())
    };
    let (columns, rows) = (range(0, width), range(1, height));
    let visited = columns.len() * rows.len() + 1;
    for y in rows {
        for x in columns.clone() {
            let p = [x as f64 + 0.5, y as f64 + 0.5];
            let part = |a: Point, b: Point| {
                ((a[0] - p[0]) * (b[1] - p[1]) - (a[1] - p[1]) * (b[0] - p[0])) / whole
            };
            let parts = [part(b, c), part(c, a), part(a, b)];
            // A little more, so that no gaps show between neighbours.
            if parts.iter().all(|part| *part >= -1e-6) {
                let mix = |i: usize| (0..3).map(|v| corners[v].color[i] * parts[v]).sum::<f64>();
                put(y * width + x, [mix(0), mix(1), mix(2)]);
            }
        }
    }
    visited
}

struct Bits {
    data: Vec<u8>,
    at: usize,
}

impl Bits {
    fn take(&mut self, count: usize) -> Option<u32> {
        if self.at + count > self.data.len() * 8 {
            return None;
        }
        let mut value = 0u64;
        for _ in 0..count {
            let bit = self.data[self.at / 8] >> (7 - self.at % 8) & 1;
            value = value << 1 | u64::from(bit);
            self.at += 1;
        }
        Some(value as u32)
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
}

struct MeshReader<'a> {
    bits: Bits,
    coordinate: usize,
    component: usize,
    flag: usize,
    decode: Vec<[f64; 2]>,
    /// `None`: the values are the input of a function.
    space: Option<&'a ColorSpace>,
}

impl MeshReader<'_> {
    fn value(&mut self, bits: usize, index: usize) -> Option<f64> {
        let most = ((1u64 << bits) - 1) as f64;
        let [low, high] = self.decode[index];
        Some(low + f64::from(self.bits.take(bits)?) / most * (high - low))
    }

    fn point(&mut self) -> Option<Point> {
        let x = self.value(self.coordinate, 0)?;
        Some([x, self.value(self.coordinate, 1)?])
    }

    fn color(&mut self) -> Option<[f64; 3]> {
        let Some(space) = self.space else {
            return Some([self.value(self.component, 2)?, 0.0, 0.0]);
        };
        let values: Option<Vec<f64>> = (0..space.components())
            .map(|index| self.value(self.component, index + 2))
            .collect();
        Some(space.rgb(&values?))
    }

    fn vertex(&mut self) -> Option<Vertex> {
        let vertex = Vertex {
            at: self.point()?,
            color: self.color()?,
        };
        self.bits.align();
        Some(vertex)
    }

    fn free(&mut self) -> Vec<[Vertex; 3]> {
        let mut out: Vec<[Vertex; 3]> = Vec::new();
        while out.len() < MAX_TRIANGLES {
            let Some(flag) = self.bits.take(self.flag) else {
                break;
            };
            let Some(vertex) = self.vertex() else { break };
            let next = match (flag & 3, out.last()) {
                (1, Some([_, b, c])) => [*b, *c, vertex],
                (2, Some([a, _, c])) => [*a, *c, vertex],
                _ => {
                    let mut more = || {
                        self.bits.take(self.flag)?;
                        self.vertex()
                    };
                    let (Some(b), Some(c)) = (more(), more()) else {
                        break;
                    };
                    [vertex, b, c]
                }
            };
            out.push(next);
        }
        out
    }

    fn lattice(&mut self, columns: usize) -> Vec<[Vertex; 3]> {
        let mut out = Vec::new();
        let mut above: Vec<Vertex> = Vec::new();
        while out.len() < MAX_TRIANGLES {
            let row: Vec<Vertex> = (0..columns).map_while(|_| self.vertex()).collect();
            if row.len() < columns {
                break;
            }
            for (a, b) in above.windows(2).zip(row.windows(2)) {
                out.extend([[a[0], a[1], b[0]], [a[1], b[1], b[0]]]);
            }
            above = row;
        }
        out
    }

    /// Coons patches and, with `tensor`, those with four more points.
    fn patches(&mut self, tensor: bool) -> Vec<[Vertex; 3]> {
        let mut patches: Vec<([Point; 16], [[f64; 3]; 4])> = Vec::new();
        while patches.len() < MAX_TRIANGLES / 32 {
            let Some(flag) = self.bits.take(self.flag) else {
                break;
            };
            let mut points = [[0.0; 2]; 16];
            let mut colors = [[0.0; 3]; 4];
            // Three edges can be shared with the patch before.
            let shared = match (flag as usize & 3, patches.last()) {
                (0, _) | (_, None) => 0,
                (edge, Some((old, old_colors))) => {
                    for index in 0..4 {
                        points[index] = old[(edge * 3 + index) % 12];
                    }
                    colors[0] = old_colors[edge];
                    colors[1] = old_colors[(edge + 1) % 4];
                    1
                }
            };
            let count = if tensor { 16 } else { 12 };
            let mut read = || {
                for point in &mut points[shared * 4..count] {
                    *point = self.point()?;
                }
                for color in &mut colors[shared * 2..] {
                    *color = self.color()?;
                }
                Some(())
            };
            if read().is_none() {
                break;
            }
            self.bits.align();
            patches.push((points, colors));
        }
        let steps = if patches.len() > 500 { 4 } else { 12 };
        let mut out = Vec::with_capacity(patches.len() * steps * steps * 2);
        for (points, colors) in &patches {
            let grid = control_points(points, tensor);
            let at = |i: usize, j: usize| {
                let (u, v) = (i as f64 / steps as f64, j as f64 / steps as f64);
                let (bu, bv) = (bernstein(u), bernstein(v));
                let mut at = [0.0; 2];
                for (row, bu) in grid.iter().zip(bu) {
                    for (p, bv) in row.iter().zip(bv) {
                        at[0] += p[0] * bu * bv;
                        at[1] += p[1] * bu * bv;
                    }
                }
                let color = [0, 1, 2].map(|c| {
                    let start = colors[0][c] * (1.0 - v) + colors[1][c] * v;
                    let end = colors[3][c] * (1.0 - v) + colors[2][c] * v;
                    start * (1.0 - u) + end * u
                });
                Vertex { at, color }
            };
            for i in 0..steps {
                for j in 0..steps {
                    let (a, b) = (at(i, j), at(i, j + 1));
                    let (c, d) = (at(i + 1, j), at(i + 1, j + 1));
                    out.extend([[a, b, c], [b, d, c]]);
                }
            }
        }
        out
    }
}

fn bernstein(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
}

/// The 4 x 4 points of a patch, from the order in the file: around the edge,
/// then the inner ones. Without inner points these follow from the edge.
fn control_points(p: &[Point; 16], tensor: bool) -> [[Point; 4]; 4] {
    let mut g = [
        [p[0], p[1], p[2], p[3]],
        [p[11], p[12], p[13], p[4]],
        [p[10], p[15], p[14], p[5]],
        [p[9], p[8], p[7], p[6]],
    ];
    if !tensor {
        // The corner nearest to an inner point is at (i, j).
        let inner = |i: usize, j: usize| {
            let (far_i, far_j) = (3 - i, 3 - j);
            let step = |from: usize| if from == 0 { 1 } else { 2 };
            let (si, sj) = (step(i), step(j));
            [0, 1].map(|c| {
                (-4.0 * g[i][j][c] + 6.0 * (g[i][sj][c] + g[si][j][c])
                    - 2.0 * (g[i][far_j][c] + g[far_i][j][c])
                    + 3.0 * (g[far_i][sj][c] + g[si][far_j][c])
                    - g[far_i][far_j][c])
                    / 9.0
            })
        };
        let inside = [inner(0, 0), inner(0, 3), inner(3, 0), inner(3, 3)];
        [g[1][1], g[1][2], g[2][1], g[2][2]] = inside;
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_patch_is_the_square_itself() {
        // The edge of a square of 3, its points a third apart.
        let edge = [
            [0.0, 0.0],
            [0.0, 1.0],
            [0.0, 2.0],
            [0.0, 3.0],
            [1.0, 3.0],
            [2.0, 3.0],
            [3.0, 3.0],
            [3.0, 2.0],
            [3.0, 1.0],
            [3.0, 0.0],
            [2.0, 0.0],
            [1.0, 0.0],
        ];
        let mut points = [[0.0; 2]; 16];
        points[..12].copy_from_slice(&edge);
        for (i, row) in control_points(&points, false).iter().enumerate() {
            for (j, p) in row.iter().enumerate() {
                let close = (p[0] - i as f64).abs() + (p[1] - j as f64).abs() < 1e-9;
                assert!(close, "{i} {j}: {p:?}");
            }
        }
    }

    #[test]
    fn triangles_mix_their_corners() {
        let corner = |x, y, color| Vertex { at: [x, y], color };
        let corners = [
            corner(0.0, 0.0, [1.0, 0.0, 0.0]),
            corner(8.0, 0.0, [0.0, 1.0, 0.0]),
            corner(0.0, 8.0, [0.0, 0.0, 1.0]),
        ];
        let mut out = vec![None; 64];
        paint_triangle(&corners, 8, 8, |index, color| out[index] = Some(color));
        assert_eq!(out.iter().flatten().count(), 36);
        let [r, g, b] = out[2 * 8 + 1].unwrap();
        assert!((r - 0.5).abs() < 1e-9 && (g - 1.5 / 8.0).abs() < 1e-9);
        assert!((b - 2.5 / 8.0).abs() < 1e-9);
    }
}
