//! Transitions: the list, and what the slide has.

use std::sync::{Arc, LazyLock};

use gpui::RenderImage;

/// A picture that is drawn when it is first needed: all of a gallery take
/// longer than the start of the app.
pub type LatePicture =
    LazyLock<Option<Arc<RenderImage>>, Box<dyn FnOnce() -> Option<Arc<RenderImage>> + Send>>;

/// One transition of the gallery.
#[derive(Debug)]
pub struct OfferedChange {
    pub name: &'static str,
    /// Stands above those of its kind.
    pub group: &'static str,
    pub help: &'static str,
    pub options: Vec<&'static str>,
    /// How it looks half way.
    pub picture: LatePicture,
}

impl PartialEq for OfferedChange {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// What a slide's transition does with sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlideSound {
    #[default]
    None,
    /// The sound of a slide before ends.
    Stop,
    /// The one at this index of the list.
    Offered(usize),
    /// That of a file; as a command it asks for one.
    File,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideChangeState {
    pub offered: &'static [OfferedChange],
    /// The slide's transition in the list, and its option.
    pub at: Option<(usize, usize)>,
    /// The slide has a transition, in the list or not.
    pub any: bool,
    pub sounds: &'static [&'static str],
    pub sound: SlideSound,
    /// The name of the sound.
    pub sound_name: String,
    /// The sound starts over until another comes.
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideChangeCommand {
    None,
    /// The one at this index of the list.
    Kind(usize),
    /// This option of the one the slide has.
    Option(usize),
    /// Shows it once on the slide.
    Preview,
    Sound(SlideSound),
    /// Whether the sound starts over until another comes.
    Repeat(bool),
}
