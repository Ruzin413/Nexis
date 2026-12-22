//! The icons that conditional formatting puts in cells.

use gpui::{BorderStyle, Bounds, Hsla, PathBuilder, Pixels, point, px, quad, rgb, size};

use crate::paint::Draw;
use crate::rules::Icon;

const GREEN: u32 = 0x3a9b5c;
const YELLOW: u32 = 0xeab42d;
const RED: u32 = 0xd64550;
const PINK: u32 = 0xf2a3a6;
const GREY: u32 = 0x7f7f7f;
const PALE: u32 = 0xd0d0d0;
const BLACK: u32 = 0x3b3b3b;
const BLUE: u32 = 0x4a7fc4;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// Pointing this many degrees below the right.
    Arrow(f32),
    Circle,
    /// A circle with a sign in it, or the sign alone.
    Sign(Mark, bool),
    Diamond,
    /// Pointing up or down.
    Triangle(bool),
    Dash,
    Flag,
    /// So many of the bars filled.
    Bars(usize),
    /// So many quarters of a circle filled.
    Quarters(usize),
    /// So many halves of a star filled.
    Star(usize),
    /// So many of four boxes filled.
    Boxes(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Check,
    Bang,
    Cross,
}

/// Shape and colour of the icon at `place`, 0 for the lowest values.
fn shape_of(set: &str, place: usize) -> (Shape, u32) {
    let count = set.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(3) as usize;
    let top = count.saturating_sub(1);
    let place = place.min(top);
    let part = place as f32 / top.max(1) as f32;
    let traffic = match (count, place) {
        (4, 0) => BLACK,
        (4, n) => [RED, YELLOW, GREEN][n - 1],
        (_, 0) => RED,
        (_, n) if n == top => GREEN,
        _ => YELLOW,
    };
    let signal = match place {
        0 => RED,
        n if n == top => GREEN,
        _ => YELLOW,
    };
    let sign = |in_circle| {
        let mark = match place {
            0 => Mark::Cross,
            n if n == top => Mark::Check,
            _ => Mark::Bang,
        };
        (Shape::Sign(mark, in_circle), signal)
    };
    match set.get(1..).unwrap_or("") {
        "Arrows" => (Shape::Arrow(90.0 - 180.0 * part), signal),
        "ArrowsGray" => (Shape::Arrow(90.0 - 180.0 * part), GREY),
        "Flags" => (Shape::Flag, signal),
        "Signs" => match place {
            0 => (Shape::Diamond, RED),
            1 => (Shape::Triangle(true), YELLOW),
            _ => (Shape::Circle, GREEN),
        },
        "Symbols" => sign(true),
        "Symbols2" => sign(false),
        "RedToBlack" => (Shape::Circle, [BLACK, GREY, PINK, RED][place.min(3)]),
        "Rating" => (Shape::Bars(place + usize::from(count == 4)), BLUE),
        "Quarters" => (Shape::Quarters(place), GREY),
        "Stars" => (Shape::Star(place), YELLOW),
        "Triangles" => match place {
            0 => (Shape::Triangle(false), RED),
            1 => (Shape::Dash, YELLOW),
            _ => (Shape::Triangle(true), GREEN),
        },
        "Boxes" => (Shape::Boxes(place), BLUE),
        _ => (Shape::Circle, traffic),
    }
}

fn color(c: u32) -> Hsla {
    rgb(c).into()
}

/// A piece of an icon, its points in parts of the icon's size.
pub(crate) struct Outline {
    pub points: Vec<(f32, f32)>,
    pub color: u32,
    /// Width of the line, in parts of the icon's size; `None` is filled.
    pub stroke: Option<f32>,
    /// A circle, and the colour of its edge.
    round: Option<u32>,
}

#[derive(Default)]
struct Pen(Vec<Outline>);

impl Pen {
    fn polygon(&mut self, points: &[(f32, f32)], color: u32) {
        self.0.push(Outline {
            points: points.to_vec(),
            color,
            stroke: None,
            round: None,
        });
    }

    fn stroke(&mut self, points: &[(f32, f32)], color: u32) {
        self.polygon(points, color);
        self.0.last_mut().expect("just added").stroke = Some(0.12);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        self.polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], c);
    }

    fn circle(&mut self, inside: u32, edge: u32) {
        let ring = |r: f32| -> Vec<(f32, f32)> {
            let at = |i: usize| (i as f32 * 10.0).to_radians();
            (0..36)
                .map(|i| (0.5 + r * at(i).cos(), 0.5 + r * at(i).sin()))
                .collect()
        };
        self.polygon(&ring(0.44), edge);
        self.0.last_mut().expect("just added").round = Some(edge);
        if inside != edge {
            self.polygon(&ring(0.38), inside);
            self.0.last_mut().expect("just added").round = Some(edge);
        }
    }

    fn mark(&mut self, mark: Mark, c: u32) {
        match mark {
            Mark::Check => self.stroke(&[(0.27, 0.52), (0.44, 0.68), (0.73, 0.34)], c),
            Mark::Bang => {
                self.rect(0.44, 0.24, 0.13, 0.32, c);
                self.rect(0.44, 0.64, 0.13, 0.13, c);
            }
            Mark::Cross => {
                self.stroke(&[(0.32, 0.32), (0.68, 0.68)], c);
                self.stroke(&[(0.68, 0.32), (0.32, 0.68)], c);
            }
        }
    }
}

/// The corners of a star with five points.
fn star() -> Vec<(f32, f32)> {
    let corner = |i: usize| {
        let r = if i.is_multiple_of(2) { 0.5 } else { 0.21 };
        let a = (i as f32 * 36.0 - 90.0).to_radians();
        (0.5 + r * a.cos(), 0.53 + r * a.sin())
    };
    (0..10).map(corner).collect()
}

/// Draws an icon in the square `b`.
pub(crate) fn draw(d: &mut Vec<Draw>, icon: &Icon, b: Bounds<Pixels>, clip: Bounds<Pixels>) {
    let at = |x: f32, y: f32| b.origin + point(b.size.width * x, b.size.height * y);
    for part in outlines(icon) {
        if let Some(edge) = part.round {
            let r = part.points[0].0 - 0.5;
            let round = Bounds::new(
                at(0.5 - r, 0.5 - r),
                size(b.size.width * 2.0 * r, b.size.height * 2.0 * r),
            );
            let q = quad(
                round,
                round.size.width / 2.0,
                color(part.color),
                px(0.),
                color(edge),
                BorderStyle::Solid,
            );
            d.push(Draw::Quad(q, clip));
            continue;
        }
        let mut path = match part.stroke {
            Some(width) => PathBuilder::stroke(b.size.width * width),
            None => PathBuilder::fill(),
        };
        for (i, &(x, y)) in part.points.iter().enumerate() {
            match i {
                0 => path.move_to(at(x, y)),
                _ => path.line_to(at(x, y)),
            }
        }
        if part.stroke.is_none() {
            path.close();
        }
        if let Ok(path) = path.build() {
            d.push(Draw::Path(path, color(part.color), clip));
        }
    }
}

/// What an icon is made of, the piece at the back first.
pub(crate) fn outlines(icon: &Icon) -> Vec<Outline> {
    let (shape, c) = shape_of(&icon.set, icon.place);
    let mut pen = Pen::default();
    match shape {
        Shape::Arrow(degrees) => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let points = [
                (0.46, 0.0),
                (0.02, -0.42),
                (0.02, -0.17),
                (-0.44, -0.17),
                (-0.44, 0.17),
                (0.02, 0.17),
                (0.02, 0.42),
            ];
            let turned = points.map(|(x, y)| (0.5 + x * cos - y * sin, 0.5 + x * sin + y * cos));
            pen.polygon(&turned, c);
        }
        Shape::Circle => pen.circle(c, c),
        Shape::Sign(mark, true) => {
            pen.circle(c, c);
            pen.mark(mark, 0xffffff);
        }
        Shape::Sign(mark, false) => pen.mark(mark, c),
        Shape::Diamond => pen.polygon(&[(0.5, 0.03), (0.97, 0.5), (0.5, 0.97), (0.03, 0.5)], c),
        Shape::Triangle(true) => pen.polygon(&[(0.5, 0.08), (0.96, 0.9), (0.04, 0.9)], c),
        Shape::Triangle(false) => pen.polygon(&[(0.04, 0.1), (0.96, 0.1), (0.5, 0.92)], c),
        Shape::Dash => pen.rect(0.08, 0.4, 0.84, 0.2, c),
        Shape::Flag => {
            pen.rect(0.16, 0.06, 0.1, 0.88, GREY);
            pen.polygon(&[(0.26, 0.08), (0.92, 0.32), (0.26, 0.56)], c);
        }
        Shape::Bars(on) => {
            for i in 0..4 {
                let h = 0.25 + 0.2 * i as f32;
                let c = if i < on { c } else { PALE };
                pen.rect(0.06 + 0.23 * i as f32, 0.94 - h, 0.18, h, c);
            }
        }
        Shape::Quarters(on) => {
            pen.circle(0xffffff, c);
            if on == 4 {
                pen.circle(c, c);
            } else if on > 0 {
                let mut points = vec![(0.5, 0.5)];
                points.extend((0..=on * 6).map(|i| {
                    let a = (i as f32 * 15.0 - 90.0).to_radians();
                    (0.5 + 0.43 * a.cos(), 0.5 + 0.43 * a.sin())
                }));
                pen.polygon(&points, c);
            }
        }
        Shape::Star(halves) => {
            let all = star();
            pen.polygon(&all, if halves == 2 { c } else { PALE });
            if halves == 1 {
                // From the lowest inner corner round the left to the top.
                let left: Vec<_> = all[5..].iter().chain(&all[..1]).copied().collect();
                pen.polygon(&left, c);
            }
        }
        Shape::Boxes(on) => {
            let places = [(0.08, 0.53), (0.53, 0.53), (0.08, 0.08), (0.53, 0.08)];
            for (i, (x, y)) in places.into_iter().enumerate() {
                pen.rect(x, y, 0.39, 0.39, if i < on { c } else { PALE });
            }
        }
    }
    pen.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_go_from_bad_to_good() {
        let shapes = |set: &str, n: usize| -> Vec<_> { (0..n).map(|i| shape_of(set, i)).collect() };
        assert_eq!(
            shapes("3Arrows", 3),
            [
                (Shape::Arrow(90.0), RED),
                (Shape::Arrow(0.0), YELLOW),
                (Shape::Arrow(-90.0), GREEN)
            ]
        );
        assert_eq!(shape_of("5Arrows", 3), (Shape::Arrow(-45.0), YELLOW));
        let lights = [BLACK, RED, YELLOW, GREEN].map(|c| (Shape::Circle, c));
        assert_eq!(shapes("4TrafficLights", 4), lights);
        assert_eq!(shape_of("4Rating", 0).0, Shape::Bars(1));
        assert_eq!(shape_of("5Rating", 0).0, Shape::Bars(0));
        assert_eq!(shape_of("5Quarters", 4).0, Shape::Quarters(4));
        // An unknown set or place still draws something.
        assert_eq!(shape_of("7Hearts", 99), (Shape::Circle, GREEN));
        assert_eq!(shape_of("", 0), (Shape::Circle, RED));
    }
}
