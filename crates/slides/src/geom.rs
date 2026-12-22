//! Outlines every shape can need. Those of its own are in [`crate::form`].

use ed_render::Rect;
use ed_render::shape;

pub use ed_render::rect_path as rect;
pub use ed_render::shape::{ellipse, rounded};

/// Where the whole picture goes so that what `crop` leaves fills `frame`.
pub fn cropped(frame: Rect, crop: ed_model::slides::Crop) -> Rect {
    let sides = [crop.left, crop.top, crop.right, crop.bottom];
    shape::uncropped(frame, sides.map(|v| v as f32 / 100_000.0))
}
