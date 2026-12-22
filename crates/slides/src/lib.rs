//! Slide layout and editing, without any UI dependency. See Plan.md.
//!
//! [`Renderer`] lays a slide out into a display list at any scale: the
//! background, the layout's and master's own shapes, then the slide's
//! shapes with fills, outlines, text, pictures and tables. It keeps each
//! slide's result and lays a slide out again only when it changed.
//!
//! Text is set with the Word editor's paragraph layout
//! ([`ed_editor::rich::text`]), so both editors wrap, align and place the
//! cursor in the same way.

pub mod editor;
mod fills;
pub mod geom;
pub mod looks;
pub mod scene;
pub mod shapes;
pub mod text;
pub mod textedit;

#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod looks_tests;
#[cfg(test)]
mod tests;

pub use editor::{Deck, DeckOp, SlideEditor, View};
pub use scene::{BoxKind, Renderer, ShapeBox, SlideScene, background_rgb, prompt_text};
pub use shapes::{Handle, NewShape};
pub use text::{EMU_PER_PX, TextBox, px};
pub use textedit::{TextClip, TextState};

/// Fonts asked for and how they were matched.
pub type Fonts = ed_editor::rich::text::FontCache;
