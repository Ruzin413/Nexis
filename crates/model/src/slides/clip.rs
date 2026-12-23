//! Videos and sounds on slides.

use std::sync::Arc;

use super::*;

/// Where a clip's bytes are.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClipSource {
    /// Key into [`Presentation::media`].
    Inside(String),
    /// A file next to the presentation, or an address.
    Linked(String),
}

/// What makes a picture a video or a sound; the picture shows until it
/// plays.
///
/// When it starts is an effect of the slide, as for everything else that
/// happens there: see [`Slide::clip_start`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Clip {
    /// It has no moving picture.
    pub sound: bool,
    pub source: ClipSource,
    /// In thousandths of a percent.
    pub volume: u32,
    pub mute: bool,
    /// It starts over until the slide goes on.
    pub repeat: bool,
    /// A video that fills the screen while it plays.
    pub full_screen: bool,
    /// It is not there while it does not play.
    pub hide: bool,
    /// How many slides it goes on for: 1 is its own only.
    pub slides: u32,
    /// Milliseconds left out at the start and at the end.
    pub cut: [u32; 2],
    /// Milliseconds the sound takes to come and to go.
    pub fade: [u32; 2],
    /// It was said while the show was recorded.
    pub narration: bool,
}

/// [`Clip::slides`] of a sound that goes on to the end.
pub const ALL_SLIDES: u32 = 999;

impl Clip {
    pub fn new(sound: bool, source: ClipSource) -> Self {
        Clip {
            sound,
            source,
            volume: 80_000,
            mute: false,
            repeat: false,
            full_screen: false,
            hide: false,
            slides: 1,
            cut: [0; 2],
            fade: [0; 2],
            narration: false,
        }
    }

    /// The key of its bytes, when they are in the presentation.
    pub fn media(&self) -> Option<&str> {
        match &self.source {
            ClipSource::Inside(key) => Some(key),
            ClipSource::Linked(_) => None,
        }
    }

    pub(crate) fn check(&self) -> bool {
        self.volume <= 100_000 && (1..=ALL_SLIDES).contains(&self.slides)
    }
}

/// When a clip starts in the slide show. A click on it plays it at any time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClipStart {
    /// Only with a click on it.
    #[default]
    Clicked,
    /// With a click anywhere, when its turn comes.
    InTurn,
    /// By itself.
    Alone,
}

const PLAY: &str = "playFrom(";

/// Whether an effect starts the clip it is on.
fn plays(a: &Animation) -> bool {
    a.trigger.is_none()
        && matches!(&a.effect, AnimationEffect::Other { raw, .. } if raw.contains(PLAY))
}

impl Animation {
    /// The effect that starts a clip which takes `long` milliseconds.
    pub fn play(shape: ShapeId, start: AnimationStart, long: u32) -> Self {
        let long = long.clamp(1, 3_600_000);
        let raw = format!(
            r#"<p:par><p:cTn id="1" presetID="1" presetClass="mediacall" presetSubtype="0" fill="hold" nodeType="afterEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:cmd type="call" cmd="{PLAY}0.0)"><p:cBhvr><p:cTn id="2" dur="{long}" fill="hold"/><p:tgtEl><p:spTgt spid="1"/></p:tgtEl></p:cBhvr></p:cmd></p:childTnLst></p:cTn></p:par>"#
        );
        Animation {
            start,
            duration: long,
            ..Animation::new(
                shape,
                AnimationEffect::Other {
                    name: "Play".into(),
                    raw: Arc::from(raw),
                },
                AnimationKind::Emphasis,
            )
        }
    }
}

/// What an effect does with the clip it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipCall {
    /// From this moment on, in milliseconds.
    Play(u32),
    /// Pauses it, or goes on with it.
    Toggle,
    Stop,
}

impl Animation {
    /// The effect that pauses a clip with a click on it, or plays it.
    pub fn pause(shape: ShapeId) -> Self {
        let raw = r#"<p:par><p:cTn id="1" presetID="2" presetClass="mediacall" presetSubtype="0" fill="hold" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:cmd type="call" cmd="togglePause"><p:cBhvr><p:cTn id="2" dur="1" fill="hold"/><p:tgtEl><p:spTgt spid="1"/></p:tgtEl></p:cBhvr></p:cmd></p:childTnLst></p:cTn></p:par>"#;
        Animation {
            duration: 1,
            trigger: Some(shape),
            ..Animation::new(
                shape,
                AnimationEffect::Other {
                    name: "Pause".into(),
                    raw: Arc::from(raw),
                },
                AnimationKind::Emphasis,
            )
        }
    }

    pub fn call(&self) -> Option<ClipCall> {
        let AnimationEffect::Other { raw, .. } = &self.effect else {
            return None;
        };
        let (_, rest) = raw.split_once("<p:cmd ")?;
        let (_, rest) = rest.split_once(" cmd=\"")?;
        let command = rest.split('"').next()?;
        match command {
            "togglePause" | "pause" | "resume" => Some(ClipCall::Toggle),
            "stop" => Some(ClipCall::Stop),
            _ => {
                let from = command.strip_prefix("play")?;
                let from = from.strip_prefix("From(").and_then(|f| f.strip_suffix(')'));
                let from = from.and_then(|f| f.parse::<f64>().ok()).unwrap_or(0.0);
                Some(ClipCall::Play((from * 1000.0) as u32))
            }
        }
    }
}

impl Shape {
    pub fn clip(&self) -> Option<&Clip> {
        match &self.kind {
            ShapeKind::Picture(p) => p.clip.as_deref(),
            _ => None,
        }
    }
}

impl Slide {
    pub fn clip_start(&self, shape: ShapeId) -> ClipStart {
        let mut own = self.animations.iter().filter(|a| a.shape == shape);
        match own.find(|a| plays(a)).map(|a| a.start) {
            None => ClipStart::Clicked,
            Some(AnimationStart::OnClick) => ClipStart::InTurn,
            Some(_) => ClipStart::Alone,
        }
    }

    /// The slide's effects when the clip `shape`, which takes `long`
    /// milliseconds (0 when that is not known), starts like this.
    pub fn with_clip_start(&self, shape: ShapeId, start: ClipStart, long: u32) -> Vec<Animation> {
        let mut list = self.animations.clone();
        let at = list.iter().position(|a| a.shape == shape && plays(a));
        let how = match start {
            ClipStart::Clicked => {
                list.retain(|a| a.shape != shape || !plays(a));
                return list;
            }
            ClipStart::InTurn => AnimationStart::OnClick,
            ClipStart::Alone => AnimationStart::AfterPrevious,
        };
        match at {
            Some(i) => {
                list[i].start = how;
                if long > 0 {
                    list[i].duration = long.min(3_600_000);
                }
            }
            None => list.push(Animation::play(shape, how, long)),
        }
        list
    }
}
