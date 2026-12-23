//! Videos and sounds: the Media group and the Playback tab.

/// When a clip starts in the show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipBegin {
    /// With a click anywhere, when its turn comes.
    #[default]
    InTurn,
    /// By itself.
    Alone,
    /// Only with a click on it.
    Clicked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideClipCommand {
    /// Ask for a file and put it on the slide.
    Video,
    Audio,
    /// Plays the selected one on the slide, or stops it.
    Play,
    Begin(ClipBegin),
    /// In thousandths of a percent.
    Volume(u32),
    Mute(bool),
    Repeat(bool),
    /// It is not there while it does not play.
    Hide(bool),
    FullScreen(bool),
    /// It goes on when the slide does.
    AcrossSlides(bool),
    /// Milliseconds the sound takes to come.
    FadeIn(u32),
    FadeOut(u32),
    /// Asks for the time where it starts and ends.
    Trim,
    /// Ask for a picture that stands for it while it does not play.
    Poster,
    /// The picture it is at now stands for it.
    PosterHere,
}

/// The selected video or sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideClipState {
    pub any: bool,
    pub sound: bool,
    pub begin: ClipBegin,
    pub volume: u32,
    pub mute: bool,
    pub repeat: bool,
    pub hide: bool,
    pub full_screen: bool,
    pub across_slides: bool,
    pub fade: [u32; 2],
    /// Something is cut off.
    pub cut: bool,
    /// It plays on the slide now.
    pub plays: bool,
}
