//! Outlines of the shapes on slides, from [`ed_render::shape`]. Presets not
//! known there are drawn as their box.

use ed_model::slides::Geometry;
use ed_render::shape::{self, preset};
use ed_render::{PathCmd, Rect};

pub use ed_render::rect_path as rect;
pub use ed_render::shape::{ellipse, rounded};

/// The outline of `g` in `r`, and whether it is closed (can be filled).
pub fn outline(g: &Geometry, r: Rect) -> (Vec<PathCmd>, bool) {
    preset(shape_name(g), r, &[]).unwrap_or_else(|| (rect(r), true))
}

fn shape_name(g: &Geometry) -> &str {
    match g {
        Geometry::Line => "line",
        g => g.preset_name(),
    }
}

/// Where the whole picture goes so that what `crop` leaves fills `frame`.
pub fn cropped(frame: Rect, crop: ed_model::slides::Crop) -> Rect {
    let sides = [crop.left, crop.top, crop.right, crop.bottom];
    shape::uncropped(frame, sides.map(|v| v as f32 / 100_000.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_render::Point;

    #[test]
    fn lines_are_open_and_others_closed() {
        let r = Rect::new(10.0, 10.0, 100.0, 50.0);
        let (path, closed) = outline(&Geometry::Line, r);
        assert!(!closed);
        assert_eq!(
            path,
            vec![
                PathCmd::MoveTo(Point::new(10.0, 10.0)),
                PathCmd::LineTo(Point::new(110.0, 60.0))
            ]
        );
        let (tri, closed) = outline(&Geometry::Preset("triangle".into()), r);
        assert!(closed);
        assert_eq!(tri[0], PathCmd::MoveTo(Point::new(60.0, 10.0)));
        // An unknown preset is its box.
        let unknown = Geometry::Preset("gear9000".into());
        assert_eq!(outline(&unknown, r).0, rect(r));
    }
}
