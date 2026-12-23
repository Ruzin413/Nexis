//! What is drawn on the slides during a show, and the light of the pointer.
//! All of it is in slide pixels, so that every window shows it in its place.

use std::collections::HashMap;

use ed_model::slides::SlideId;
use ed_render::Point;
use gpui::{Bounds, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Window, point, px, rgba};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Arrow,
    Laser,
    Pen,
    Highlighter,
    Eraser,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: u32,
    pub wide: bool,
    pub points: Vec<Point>,
}

/// The least way between two points of a line, and how near the eraser gets.
const STEP: f32 = 1.5;
const REACH: f32 = 8.0;

#[derive(Default)]
pub struct Ink {
    pub tool: Tool,
    pub pen: u32,
    slides: HashMap<SlideId, Vec<Stroke>>,
    drawing: bool,
    pub laser: Option<Point>,
}

fn far(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// How far `p` is from the line between `a` and `b`.
fn beside(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let long = dx * dx + dy * dy;
    if long <= f32::EPSILON {
        return far(p, a);
    }
    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / long;
    let t = t.clamp(0.0, 1.0);
    far(p, Point::new(a.x + t * dx, a.y + t * dy))
}

impl Ink {
    pub fn new(pen: u32) -> Self {
        Ink {
            pen,
            ..Ink::default()
        }
    }

    pub fn of(&self, slide: SlideId) -> &[Stroke] {
        self.slides.get(&slide).map_or(&[], Vec::as_slice)
    }

    /// The mouse holds something that works on the slide.
    pub fn draws(&self) -> bool {
        matches!(self.tool, Tool::Pen | Tool::Highlighter | Tool::Eraser)
    }

    /// The button went down with a tool that works on the slide.
    pub fn press(&mut self, slide: SlideId, p: Point) {
        self.drawing = true;
        let wide = match self.tool {
            Tool::Pen => false,
            Tool::Highlighter => true,
            Tool::Eraser => return self.erase(slide, p),
            Tool::Arrow | Tool::Laser => return,
        };
        self.slides.entry(slide).or_default().push(Stroke {
            color: if wide { 0xFFFF00 } else { self.pen },
            wide,
            points: vec![p],
        });
    }

    /// The mouse went on; true when something looks different.
    pub fn go(&mut self, slide: SlideId, p: Point) -> bool {
        if self.tool == Tool::Laser {
            self.laser = Some(p);
            return true;
        }
        if !self.drawing {
            return false;
        }
        if self.tool == Tool::Eraser {
            self.erase(slide, p);
            return true;
        }
        let last = self.slides.get_mut(&slide).and_then(|s| s.last_mut());
        let Some(points) = last.map(|s| &mut s.points) else {
            return false;
        };
        let on = points.last().is_none_or(|q| far(*q, p) >= STEP);
        if on {
            points.push(p);
        }
        on
    }

    pub fn release(&mut self) {
        self.drawing = false;
    }

    pub fn choose(&mut self, tool: Tool) {
        self.tool = tool;
        self.drawing = false;
        self.laser = None;
    }

    /// Takes away every line the eraser touches.
    fn erase(&mut self, slide: SlideId, p: Point) {
        let Some(all) = self.slides.get_mut(&slide) else {
            return;
        };
        all.retain(|s| {
            let near = |ab: &[Point]| beside(p, ab[0], ab[1]) < REACH;
            let one = s.points.len() == 1 && far(p, s.points[0]) < REACH;
            !one && !s.points.windows(2).any(near)
        });
    }

    pub fn clear(&mut self, slide: SlideId) {
        self.slides.remove(&slide);
    }
}

/// The lines and the light, over a slide `scale` times as large at `corner`.
pub fn paint(
    strokes: &[Stroke],
    laser: Option<Point>,
    to: (Bounds<Pixels>, f32, Point),
    window: &mut Window,
) {
    let (bounds, scale, corner) = to;
    let at = |p: &Point| {
        point(
            bounds.origin.x + px(corner.x + p.x * scale),
            bounds.origin.y + px(corner.y + p.y * scale),
        )
    };
    for s in strokes {
        let width = if s.wide { 18.0 } else { 3.0 } * scale;
        let color = rgba(s.color << 8 | if s.wide { 0x73 } else { 0xFF });
        let mut path = PathBuilder::stroke(px(width));
        if let PathStyle::Stroke(o) = &mut path.style {
            o.line_cap = LineCap::Round;
            o.line_join = LineJoin::Round;
        }
        let Some(first) = s.points.first() else {
            continue;
        };
        path.move_to(at(first));
        for p in &s.points[1..] {
            path.line_to(at(p));
        }
        if s.points.len() == 1 {
            path.line_to(at(&Point::new(first.x + 1.0, first.y)));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    if let Some(p) = laser {
        let center = at(&p);
        for (r, color) in [(14.0, 0xFF000030), (9.0, 0xFF000070), (5.0, 0xFF2020FF)] {
            let r = px(r);
            let area = Bounds::new(
                point(center.x - r, center.y - r),
                gpui::size(r * 2.0, r * 2.0),
            );
            window.paint_quad(gpui::fill(area, rgba(color)).corner_radii(r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: SlideId = SlideId(1);

    #[test]
    fn a_line_follows_the_mouse_while_the_button_is_down() {
        let mut ink = Ink::default();
        ink.choose(Tool::Pen);
        assert!(!ink.go(S, Point::new(5.0, 5.0)));
        ink.press(S, Point::new(10.0, 10.0));
        assert!(ink.go(S, Point::new(20.0, 10.0)));
        // Too near to be worth a point.
        assert!(!ink.go(S, Point::new(20.5, 10.0)));
        ink.release();
        assert!(!ink.go(S, Point::new(90.0, 90.0)));
        assert_eq!(
            ink.of(S)[0].points,
            [Point::new(10.0, 10.0), Point::new(20.0, 10.0)]
        );
        assert!(ink.of(SlideId(2)).is_empty());
    }

    #[test]
    fn the_eraser_takes_the_whole_line_it_touches() {
        let mut ink = Ink::default();
        ink.choose(Tool::Pen);
        for y in [0.0, 50.0] {
            ink.press(S, Point::new(0.0, y));
            ink.go(S, Point::new(100.0, y));
            ink.release();
        }
        ink.choose(Tool::Eraser);
        ink.press(S, Point::new(50.0, 25.0));
        assert_eq!(ink.of(S).len(), 2);
        ink.go(S, Point::new(50.0, 45.0));
        assert_eq!(ink.of(S).len(), 1);
        assert_eq!(ink.of(S)[0].points[0].y, 0.0);
        ink.clear(S);
        assert!(ink.of(S).is_empty());
    }

    #[test]
    fn the_light_is_only_there_with_the_laser() {
        let mut ink = Ink::default();
        ink.choose(Tool::Laser);
        assert!(ink.go(S, Point::new(3.0, 4.0)));
        assert_eq!(ink.laser, Some(Point::new(3.0, 4.0)));
        ink.choose(Tool::Arrow);
        assert_eq!(ink.laser, None);
    }
}
