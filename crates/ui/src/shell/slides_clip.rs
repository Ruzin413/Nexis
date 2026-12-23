//! Videos and sounds: the Media group of the Insert tab, and the Playback
//! tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::slides::seconds;
use crate::actions::{ClipBegin, SlideClipCommand as V, SlideCommand as C};

/// In thousandths of a percent, as the choices are called.
const VOLUMES: [(&str, u32); 3] = [("Low", 25_000), ("Medium", 50_000), ("High", 80_000)];
/// Milliseconds.
const FADES: [u32; 8] = [0, 250, 500, 1000, 1500, 2000, 3000, 5000];
const BEGINS: [(&str, ClipBegin); 3] = [
    ("In Click Sequence", ClipBegin::InTurn),
    ("Automatically", ClipBegin::Alone),
    ("When Clicked On", ClipBegin::Clicked),
];

pub(super) fn slide_media_group() -> Group {
    Group::new("media", "Media", "film")
        .item(
            Button::new("video", "film", "Video")
                .big()
                .letters("V")
                .help("Put a video from a file on the slide.")
                .does(C::Clip(V::Video)),
        )
        .item(
            Button::new("audio", "volume-2", "Audio")
                .big()
                .letters("O")
                .help("Put a sound or music from a file on the slide.")
                .does(C::Clip(V::Audio)),
        )
}

impl Shell {
    fn clip_fade(&self, out: bool) -> Field {
        let now = self.slide_ribbon.state.clip.fade[usize::from(out)];
        let (id, name, letters) = match out {
            false => ("clip-fade-in", "Fade In", "I"),
            true => ("clip-fade-out", "Fade Out", "O"),
        };
        Field::new(id, name, format!("{name}  {}", seconds(now)), 130.)
            .letters(letters)
            .help(match out {
                false => "How long the sound takes to come at the start.",
                true => "How long the sound takes to go at the end.",
            })
            .drop(move |shell, _| {
                let now = shell.slide_ribbon.state.clip.fade[usize::from(out)];
                Choices::new(FADES.iter().map(|ms| {
                    let to = if out { V::FadeOut(*ms) } else { V::FadeIn(*ms) };
                    Entry::new(seconds(*ms)).on(now == *ms).does(C::Clip(to))
                }))
            })
    }

    pub(super) fn slide_clip_groups(&self) -> Vec<Group> {
        let s = self.slide_ribbon.state.clip;
        let (icon, name) = match s.plays {
            true => ("square", "Stop"),
            false => ("play", "Play"),
        };
        let preview = Group::new("clip-preview", "Preview", "play").item(
            Button::new("clip-play", icon, name)
                .big()
                .letters("P")
                .help("Plays it on the slide, as it will in the show.")
                .does(C::Clip(V::Play)),
        );
        let what = if s.sound { "Trim Audio" } else { "Trim Video" };
        let editing = Group::new("clip-editing", "Editing", "scissors")
            .item(
                Button::new("clip-trim", "scissors", what)
                    .big()
                    .letters("T")
                    .help("Leaves out the start or the end. The file itself stays whole.")
                    .on(s.cut)
                    .does(C::Clip(V::Trim)),
            )
            .rows([
                vec![Small::from(self.clip_fade(false))],
                vec![Small::from(self.clip_fade(true))],
            ]);
        let begin = BEGINS.iter().find(|b| b.1 == s.begin).map_or("", |b| b.0);
        let start =
            Field::new("clip-start", "Start", format!("Start  {begin}"), 190.)
                .letters("U")
                .help("What starts it in the slide show. A click on it always pauses it.")
                .drop(|shell, _| {
                    let now = shell.slide_ribbon.state.clip.begin;
                    Choices::new(BEGINS.iter().map(|(name, b)| {
                        Entry::new(*name).on(now == *b).does(C::Clip(V::Begin(*b)))
                    }))
                });
        let mut options = Group::new("clip-options", "Options", "settings")
            .item(
                Button::new("clip-volume", "volume-2", "Volume")
                    .big()
                    .letters("V")
                    .help("How loud it is.")
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.clip;
                        // The one that is nearest, for others from a file.
                        let near = VOLUMES.iter().min_by_key(|v| v.1.abs_diff(now.volume));
                        let on = near.map(|v| v.1).filter(|_| !now.mute);
                        let levels = VOLUMES.iter().map(|(name, v)| {
                            Entry::new(*name)
                                .on(on == Some(*v))
                                .does(C::Clip(V::Volume(*v)))
                        });
                        let mute = Entry::new("Mute").on(now.mute);
                        let mute = mute.does(C::Clip(V::Mute(!now.mute)));
                        Choices::new(levels.chain([mute]))
                    }),
            )
            .rows([vec![Small::from(start)]]);
        let repeat = Button::new("clip-repeat", "refresh", "Loop until Stopped")
            .letters("L")
            .help("It begins again at its end, until the slide goes on.")
            .on(s.repeat)
            .does(C::Clip(V::Repeat(!s.repeat)));
        let hide = Button::new("clip-hide", "eye-off", "Hide While Not Playing")
            .letters("H")
            .help("Nothing of it is seen in the show while it does not play.")
            .on(s.hide)
            .does(C::Clip(V::Hide(!s.hide)));
        options = match s.sound {
            true => options.items([
                Button::new("clip-across", "chevrons-down", "Play Across Slides")
                    .letters("A")
                    .help("It goes on while the next slides are shown.")
                    .on(s.across_slides)
                    .does(C::Clip(V::AcrossSlides(!s.across_slides))),
                repeat,
                hide,
            ]),
            false => options.items([
                Button::new("clip-full", "monitor", "Play Full Screen")
                    .letters("F")
                    .help("It fills the screen while it plays.")
                    .on(s.full_screen)
                    .does(C::Clip(V::FullScreen(!s.full_screen))),
                repeat,
                hide,
            ]),
        };
        let mut all = vec![preview, editing, options];
        if !s.sound {
            all.push(
                Group::new("clip-poster", "Poster Frame", "image").item(
                    Button::new("clip-poster-list", "image", "Poster Frame")
                        .big()
                        .letters("R")
                        .help("The picture that stands for the video until it plays.")
                        .drop(|shell, _| {
                            let plays = shell.slide_ribbon.state.clip.plays;
                            Choices::new([
                                Entry::new("Current Frame")
                                    .enabled(plays)
                                    .does(C::Clip(V::PosterHere)),
                                Entry::new("Image from File…").does(C::Clip(V::Poster)),
                            ])
                        }),
                ),
            );
        }
        all
    }
}
