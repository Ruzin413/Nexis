//! Shapes of Office files, for documents, sheets and slides: their outlines,
//! where text goes in them, the handles that change them and the places a
//! connector docks.
//!
//! [`preset`] finds one by its name in the file; [`Custom`] builds one that is
//! drawn in the file itself (`a:custGeom`). Both give a [`Geometry`], which is
//! asked with the frame of the shape (upright, before it is mirrored or
//! turned, in pixels of 1/96 inch without the zoom) and the adjust values that
//! the file states:
//!
//! ```
//! use ed_render::Rect;
//! let star = ed_shapes::preset("star5").unwrap();
//! let frame = Rect::new(10.0, 10.0, 100.0, 80.0);
//! for outline in star.outlines(frame, &[]) {
//!     // fill outline.cmds as outline.fill says, then draw its line if
//!     // outline.stroke
//! }
//! let text = star.text_area(frame, &[]);
//! assert!(text.w < frame.w);
//! ```

mod bend;
mod curve;
mod custom;
mod diagram;
mod gallery;
mod geometry;
mod icons;
mod ink;
mod ink_file;
mod line;
mod paint;
mod presets;
mod reader;

pub use bend::{Piece, TextLine, bend};
pub use custom::{Custom, CustomCmd, CustomHandle, CustomPath, HandleRange, Value};
pub use diagram::{Diagram, DiagramGroup, DiagramShape, Entry, Measure, Paint, diagram};
pub use gallery::{Group, Preset, gallery, label};
pub use geometry::{Adjust, Fill, Geometry, Outline, Site};
pub use icons::{Icon, IconPaths, find_icons, icon, icon_groups, icons};
pub use ink::{InkPoint, InkStroke, Nib, USUAL_PRESSURE, ink_bounds, thinned};
pub use ink_file::{read_ink, write_ink};
pub use line::{Dash, EndKind, EndSize, Ended, LineEnd, dashes, with_ends};
pub use paint::{Way, gradient, see_through, shadow, stroke};
pub use presets::{preset, preset_names, warp, warp_names};
