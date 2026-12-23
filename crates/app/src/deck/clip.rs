//! Videos and sounds: taking them from files, the Playback tab, and playing
//! one on the slide in the editor.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ed_model::slides::{Clip, ClipCall, ClipStart, ShapeId, SlideError, SlideId, TransitionSound};
use ed_play::Frame;
use ed_slides::clips::{LARGEST_INSIDE, NewClip, is_sound};
use ed_slides::png::png;
use ed_ui::actions::{ClipBegin, SlideClipCommand, SlideClipState};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Div, PathPromptOptions, PromptLevel, Task, Window, div, img, prelude::*, px};

use super::SlidesView;
use crate::show::clips::Clips;

/// The one that plays on the slide in the editor, and what is known of the
/// files.
#[derive(Default)]
pub(super) struct Played {
    clips: Clips,
    now: Option<(SlideId, ShapeId)>,
    /// Shown last, to be freed.
    picture: Option<std::sync::Arc<gpui::RenderImage>>,
    /// Milliseconds, by the key or path of the file.
    lengths: HashMap<ed_model::slides::ClipSource, u32>,
    /// Looks after the sound of a transition.
    _hearing: Option<Task<()>>,
}

impl Played {
    pub fn folder(&self) -> Option<PathBuf> {
        self.clips.beside.clone()
    }
}

/// A picture of a video as a PNG file.
fn poster(frame: &Frame) -> Vec<u8> {
    let dots = frame.pixels.chunks_exact(4);
    let dots: Vec<u8> = dots.flat_map(|p| [p[2], p[1], p[0]]).collect();
    png(frame.width as usize, frame.height as usize, &dots, false)
}

/// Reads a file for the slide, or says in a sentence why not.
fn read(path: &Path) -> Result<NewClip, String> {
    let name = path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let sentence = |e: ed_play::Error| e.to_string();
    if is_sound(&name).is_none() {
        return Err(sentence(ed_play::Error::Kind));
    }
    let size = std::fs::metadata(path).map_err(|_| sentence(ed_play::Error::File))?;
    let (info, frame) = ed_play::still(path, 0, (1920, 1080)).map_err(sentence)?;
    let from = match size.len() <= LARGEST_INSIDE {
        true => Ok(std::fs::read(path).map_err(|_| sentence(ed_play::Error::File))?),
        false => Err(path.to_string_lossy().into_owned()),
    };
    let picture = frame.zip(info.size).map(|(f, size)| (poster(&f), size));
    Ok(NewClip {
        name,
        from,
        length: info.length,
        picture,
    })
}

fn begin(start: ClipStart) -> ClipBegin {
    match start {
        ClipStart::InTurn => ClipBegin::InTurn,
        ClipStart::Alone => ClipBegin::Alone,
        ClipStart::Clicked => ClipBegin::Clicked,
    }
}

impl SlidesView {
    pub(super) fn clip_state(&self) -> SlideClipState {
        let Some((id, _, clip)) = self.editor.selected_clip() else {
            return SlideClipState::default();
        };
        SlideClipState {
            any: true,
            sound: clip.sound,
            begin: begin(self.editor.clip_start().unwrap_or_default()),
            volume: clip.volume,
            mute: clip.mute,
            repeat: clip.repeat,
            hide: clip.hide,
            full_screen: clip.full_screen,
            across_slides: clip.slides > 1,
            fade: clip.fade,
            cut: clip.cut != [0, 0],
            plays: self.played.clips.plays(id),
        }
    }

    pub(super) fn clip_command(
        &mut self,
        command: SlideClipCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        use SlideClipCommand as V;
        let e = &mut self.editor;
        match command {
            V::Video | V::Audio => {
                self.pick_clip(command == V::Audio, window, cx);
                Ok(())
            }
            V::Play => {
                self.play_clip(cx);
                Ok(())
            }
            V::Begin(b) => {
                let start = match b {
                    ClipBegin::InTurn => ClipStart::InTurn,
                    ClipBegin::Alone => ClipStart::Alone,
                    ClipBegin::Clicked => ClipStart::Clicked,
                };
                let clip = e.selected_clip().map(|c| c.2.clone());
                let long = clip.and_then(|c| {
                    let long = *self.played.lengths.get(&c.source)?;
                    Some(long.saturating_sub(c.cut[0]).saturating_sub(c.cut[1]))
                });
                e.set_clip_start(start, long.unwrap_or(0))
            }
            V::Volume(v) => e.change_clip("Volume", |c| (c.volume, c.mute) = (v, false)),
            V::Mute(on) => e.change_clip("Mute", |c| c.mute = on),
            V::Repeat(on) => e.change_clip("Loop until Stopped", |c| c.repeat = on),
            V::Hide(on) => e.change_clip("Hide While Not Playing", |c| c.hide = on),
            V::FullScreen(on) => e.change_clip("Play Full Screen", |c| c.full_screen = on),
            V::AcrossSlides(on) => e.change_clip("Play Across Slides", |c| {
                c.slides = if on { ed_model::slides::ALL_SLIDES } else { 1 };
            }),
            V::FadeIn(ms) => e.change_clip("Fade In", |c| c.fade[0] = ms),
            V::FadeOut(ms) => e.change_clip("Fade Out", |c| c.fade[1] = ms),
            V::Trim => {
                self.ask_trim(window, cx);
                Ok(())
            }
            V::Poster => {
                self.pick_picture(super::tools::PictureFor::Poster, window, cx);
                Ok(())
            }
            V::PosterHere => {
                self.poster_here(window, cx);
                Ok(())
            }
        }
    }

    fn pick_clip(&mut self, sound: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ask = if sound {
            "Choose a sound"
        } else {
            "Choose a video"
        };
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(ask.into()),
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let own = path.clone();
            let new = cx.background_executor().spawn(async move { read(&own) });
            let new = new.await;
            let _ = this.update_in(cx, |this, window, cx| this.take_clip(path, new, window, cx));
        })
        .detach();
    }

    fn take_clip(
        &mut self,
        path: PathBuf,
        new: Result<NewClip, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut say = |title: &str, text: String| {
            let _answer = window.prompt(PromptLevel::Info, title, Some(&text), &["OK"], cx);
        };
        match new {
            Err(why) => say(
                "The file could not be put on the slide",
                format!("{name}: {why}"),
            ),
            Ok(new) => {
                let (length, far) = (new.length, new.from.is_err());
                match self.editor.insert_clip(new) {
                    Err(e) => say("The file could not be put on the slide", e.to_string()),
                    Ok(_) => {
                        if let Some((.., clip)) = self.editor.selected_clip() {
                            let source = clip.source.clone();
                            self.played.lengths.insert(source, length);
                        }
                        self.open_object_tab();
                        if far {
                            say(
                                "The video stays in its own file",
                                format!(
                                    "{name} is larger than 128 MB, so the presentation only \
                                     points to it. Keep both files together."
                                ),
                            );
                        }
                    }
                }
            }
        }
        self.changed(window, cx);
    }

    /// Plays the selected clip on the slide, or stops it.
    fn play_clip(&mut self, cx: &mut Context<Self>) {
        let (Some((shape, ..)), Some(slide)) =
            (self.editor.selected_clip(), self.editor.current_slide())
        else {
            return;
        };
        if self.played.clips.plays(shape) {
            self.stop_clip();
        } else {
            let pres = self.editor.presentation();
            self.played.clips.stop();
            self.played
                .clips
                .call(pres, slide, shape, ClipCall::Play(0));
            self.played.now = Some((slide, shape));
        }
        cx.notify();
    }

    /// Where the presentation is saved: videos may be beside it.
    pub fn set_folder(&mut self, folder: Option<PathBuf>) {
        self.played.clips.beside = folder;
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.played.folder()
    }

    /// The sound the slide comes with, once.
    pub(super) fn hear(&mut self, cx: &mut Context<Self>) {
        let sound = self.editor.transition().and_then(|t| t.sound.clone());
        self.stop_clip();
        let Some(TransitionSound::Play { name, media, .. }) = sound else {
            self.played._hearing = None;
            return;
        };
        let once = TransitionSound::Play {
            name,
            media,
            repeat: false,
        };
        self.played
            .clips
            .arrive(self.editor.presentation(), Some(&once));
        self.played._hearing = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let goes = this.update(cx, |this, _| {
                    this.played.clips.follow();
                    this.played.clips.sounds()
                });
                if !goes.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    pub(super) fn stop_clip(&mut self) {
        self.played.clips.stop();
        self.played.now = None;
    }

    /// The video that plays on the slide in the editor, over its picture.
    pub(super) fn render_clip(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let old = self.played.picture.take();
        let shown = self.film(window, cx);
        self.played.picture = shown.as_ref().map(|s| s.0.clone());
        if let Some(old) = old
            && self.played.picture.as_ref() != Some(&old)
        {
            window.drop_image(old).ok();
        }
        shown.map(|s| s.1)
    }

    fn film(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(std::sync::Arc<gpui::RenderImage>, Div)> {
        let (slide, shape) = self.played.now?;
        let selected = self.editor.selected_clip().map(|c| c.0);
        if self.editor.current_slide() != Some(slide) || selected != Some(shape) {
            self.stop_clip();
            return None;
        }
        self.played.clips.follow();
        if let Some(why) = self.played.clips.problem(shape) {
            self.stop_clip();
            // The window is being drawn now.
            cx.defer_in(window, move |_, window, cx| {
                let title = "This does not play";
                let _answer = window.prompt(PromptLevel::Info, title, Some(&why), &["OK"], cx);
            });
            return None;
        }
        if !self.played.clips.plays(shape) {
            self.stop_clip();
            // The button says Play again.
            cx.defer_in(window, |this, window, cx| this.changed(window, cx));
            return None;
        }
        window.request_animation_frame();
        let image = self.played.clips.picture(shape)?.clone();
        let g = self.geometry?;
        let scene = self.editor.scene(self.editor.current())?;
        let f = scene.shape(shape)?.frame;
        let (c, s) = (g.canvas, g.slide);
        let film = div()
            .absolute()
            .left(px(s.x - c.x + f.x * g.scale))
            .top(px(s.y - c.y + f.y * g.scale))
            .w(px(f.w * g.scale))
            .h(px(f.h * g.scale))
            .child(img(image.clone()).size_full());
        let seen = div()
            .absolute()
            .overflow_hidden()
            .left(px(c.x))
            .top(px(c.y))
            .w(px(c.w))
            .h(px(c.h));
        Some((image, seen.child(film)))
    }

    /// Runs `then` with the length of the selected clip's file, which may
    /// have to be read first.
    fn with_length(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, u32, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(clip) = self.editor.selected_clip().map(|c| c.2.clone()) else {
            return;
        };
        if let Some(length) = self.played.lengths.get(&clip.source).copied() {
            return then(self, length, window, cx);
        }
        let path = self.played.clips.path(self.editor.presentation(), &clip);
        cx.spawn_in(window, async move |this, cx| {
            let info = cx.background_executor().spawn(async move {
                let path = path()?;
                ed_play::still(&path, 0, (64, 64)).map(|i| i.0)
            });
            let info = info.await;
            let _ = this.update_in(cx, |this, window, cx| match info {
                Ok(info) => {
                    this.played.lengths.insert(clip.source, info.length);
                    then(this, info.length, window, cx);
                }
                Err(e) => {
                    let (title, why) = ("This does not play", e.to_string());
                    let _answer = window.prompt(PromptLevel::Info, title, Some(&why), &["OK"], cx);
                }
            });
        })
        .detach();
    }

    fn ask_trim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_length(window, cx, |this, length, window, cx| {
            let Some(clip) = this.editor.selected_clip().map(|c| c.2.clone()) else {
                return;
            };
            let long = f64::from(length) / 1000.0;
            let [from, to] = kept(&clip, length).map(|ms| f64::from(ms) / 1000.0);
            let time = |id, at: f64| Input::number(id, at).range(0.0, long).step(0.5).width(90.);
            let view = cx.entity();
            Dialog::new(if clip.sound {
                "Trim Audio"
            } else {
                "Trim Video"
            })
            .rows([
                Row::new("Start, seconds", time("from", from)),
                Row::new("End, seconds", time("to", to)),
                Row::note(format!(
                    "The whole file takes {long:.1} seconds. What is left out stays in \
                         the file and can come back."
                )),
            ])
            .on_ok(move |form, window, cx| {
                let (Some(from), Some(to)) = (form.number("from"), form.number("to")) else {
                    return Err("Give the start and the end.".into());
                };
                if to - from < 0.1 {
                    return Err("The end comes before the start.".into());
                }
                let ms = |s: f64| (s * 1000.0).round() as u32;
                let cut = [ms(from), length.saturating_sub(ms(to))];
                view.update(cx, |v, cx| {
                    let r = v.editor.trim_clip(cut, length);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
        });
    }

    /// The picture the video is at stands for it from now on.
    fn poster_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((shape, _, clip)) = self.editor.selected_clip() else {
            return;
        };
        let clip = clip.clone();
        let Some((at, _)) = self.played.clips.at(shape) else {
            return;
        };
        self.stop_clip();
        let path = self.played.clips.path(self.editor.presentation(), &clip);
        cx.spawn_in(window, async move |this, cx| {
            let still = cx.background_executor().spawn(async move {
                let frame = ed_play::still(&path()?, at, (1920, 1080))?.1;
                Ok::<_, ed_play::Error>(frame.map(|f| poster(&f)))
            });
            let still = still.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let same = this.editor.selected_clip().is_some_and(|c| c.0 == shape);
                if let Ok(Some(picture)) = still
                    && same
                {
                    let r = this.editor.set_poster(picture, "poster.png");
                    this.report(r, window, cx);
                }
            });
        })
        .detach();
    }
}

/// From where to where a clip plays, in milliseconds.
fn kept(clip: &Clip, length: u32) -> [u32; 2] {
    let to = length.saturating_sub(clip.cut[1]);
    [clip.cut[0].min(to), to]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::slides::ClipSource;

    #[test]
    fn a_poster_has_red_first() {
        let frame = Frame {
            width: 1,
            height: 1,
            pixels: vec![3, 2, 1, 0],
        };
        let file = poster(&frame);
        assert!(file.windows(4).any(|w| w == [0, 1, 2, 3]));
    }

    #[test]
    fn what_is_left_of_a_clip() {
        let mut clip = Clip::new(false, ClipSource::Linked("a.mp4".into()));
        assert_eq!(kept(&clip, 6000), [0, 6000]);
        clip.cut = [1000, 500];
        assert_eq!(kept(&clip, 6000), [1000, 5500]);
        assert_eq!(kept(&clip, 900), [400, 400]);
    }
}
