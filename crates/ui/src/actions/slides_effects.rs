//! Animations: the list, and what the selected shape has.

use std::sync::Arc;

use gpui::RenderImage;

/// One effect of the gallery.
#[derive(Debug)]
pub struct OfferedEffect {
    pub name: &'static str,
    /// Stands above those of its kind.
    pub group: &'static str,
    pub options: Vec<&'static str>,
    /// The shape half way, with where it is without the effect behind it.
    pub picture: Option<Arc<RenderImage>>,
}

impl PartialEq for OfferedEffect {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlideEffectState {
    pub offered: &'static [OfferedEffect],
    /// The current effect in the list, and its option.
    pub at: Option<(usize, usize)>,
    /// Milliseconds before it starts.
    pub delay: u32,
    /// How often it plays; `None` without an end.
    pub repeat: Option<f32>,
    /// It goes back again every time.
    pub back: bool,
    /// The slide has effects to show.
    pub any: bool,
    /// The painter holds a shape's effects.
    pub painting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlideEffectCommand {
    /// The one at this index of the list instead of those there are.
    Choose(usize),
    /// The same besides those there are.
    Add(usize),
    /// This option of the current one.
    Option(usize),
    /// Milliseconds.
    Delay(u32),
    /// How often; `None` until the slide goes on.
    Repeat(Option<u32>),
    Back(bool),
    Earlier,
    Later,
    /// Takes the shape's effects for the next one clicked.
    Painter,
    /// Plays the slide's effects in the editor.
    Preview,
}
