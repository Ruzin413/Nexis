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

pub mod actions;
pub mod anim;
mod chart;
pub mod comments;
pub mod comments_check;
pub mod design;
pub mod diagram;
pub mod editor;
pub mod effects_list;
pub mod fancy;
mod fills;
pub mod find;
pub mod form;
pub mod form_icon;
#[cfg(test)]
mod form_tests;
pub mod geom;
pub mod headers;
pub mod links;
pub mod looks;
pub mod masters;
pub mod masters_view;
pub mod moves;
pub mod outline;
pub mod painter;
pub mod scene;
pub mod sections;
pub mod shapes;
pub mod spelling;
pub mod table;
pub mod text;
pub mod textedit;
pub mod timings;
pub mod transitions;
pub mod transitions_list;

#[cfg(test)]
mod decks_tests;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod looks_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod tests;

pub use ed_chart as charts;

pub use anim::Playback;
pub use editor::{Deck, DeckOp, SlideEditor, View};
pub use find::{Found, Query};
pub use links::{link_at, link_text, parse_link, safe_url};
pub use moves::{Shown, Tint, tint_items, tinted};
pub use painter::Format;
pub use scene::{BoxKind, Renderer, ShapeBox, SlideScene, background_rgb, prompt_text};
pub use shapes::{Handle, NewShape};
pub use table::TableEdit;
pub use text::{EMU_PER_PX, TextBox, px};
pub use textedit::{TextClip, TextState};

/// Fonts asked for and how they were matched.
pub type Fonts = ed_editor::rich::text::FontCache;
