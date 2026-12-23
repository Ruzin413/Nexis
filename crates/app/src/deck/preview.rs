//! Transitions: the list for the ribbon, choosing one, and showing it once
//! on the slide in the editor.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use ed_model::slides::{SlideError, TransitionKind, TransitionSound};
use ed_slides::morph::By;
use ed_slides::sounds;
use ed_slides::transitions::picture;
use ed_slides::transitions_list::{OFFERED, key_of, kind_of, place_of};
use ed_ui::actions::{
    LatePicture, OfferedChange, SlideChangeCommand, SlideChangeState, SlideSound,
};
use gpui::{
    Context, Div, PathPromptOptions, PromptLevel, RenderImage, Window, div, prelude::*, px,
};

use super::SlidesView;
use crate::canvas::{Area, Canvas};
use crate::options::GlyphMode;
use crate::paint::Painter;
use crate::show::change::{Part, Stills, layers};
use crate::show::morphing::Player;

/// Pixels of a picture in the gallery.
const SMALL: (usize, usize) = (112, 68);
const OLD: u32 = 0xC8C6C4;
const NEW: u32 = 0xB7472A;

fn offered() -> &'static [OfferedChange] {
    static ALL: LazyLock<Vec<OfferedChange>> = LazyLock::new(|| {
        fn small(key: &str) -> Option<Arc<RenderImage>> {
            let area = Area {
                left: 0,
                top: 0,
                width: SMALL.0,
                height: SMALL.1,
            };
            let mut canvas = Canvas::new(area, ed_render::Color(0xFF));
            let cells = picture(key, SMALL, OLD, NEW);
            for (p, c) in canvas.pixels.iter_mut().zip(cells) {
                let [_, r, g, b] = c.to_be_bytes();
                *p = [r, g, b, 255];
            }
            canvas.image()
        }
        let one = |o: &'static ed_slides::transitions_list::Offered| OfferedChange {
            name: o.name,
            group: o.group,
            help: o.help,
            options: o.options.iter().map(|x| x.0).collect(),
            picture: LatePicture::new(Box::new(move || o.options.first().and_then(|x| small(x.1)))),
        };
        OFFERED.iter().map(one).collect()
    });
    &ALL
}

/// Draws the gallery's pictures, so that it opens at once.
pub(super) fn draw_pictures() {
    for o in offered() {
        LazyLock::force(&o.picture);
    }
}

/// A transition shown in the editor.
pub(super) struct Preview {
    key: String,
    stills: Stills,
    morph: Option<Player>,
    begun: Instant,
    long: Duration,
    chance: u64,
}

impl SlidesView {
    pub(super) fn change_state(&self) -> SlideChangeState {
        let now = self.editor.transition();
        let kind = now.map(|t| &t.kind);
        let kind = kind.filter(|k| **k != TransitionKind::None);
        let sound = now.and_then(|t| t.sound.as_ref());
        let (sound, sound_name, repeat) = match sound {
            None => (SlideSound::None, "No Sound".to_string(), false),
            Some(TransitionSound::Stop) => (SlideSound::Stop, "Stop Previous".to_string(), false),
            Some(s @ TransitionSound::Play { name, repeat, .. }) => match sounds::offered(s) {
                Some(i) => (
                    SlideSound::Offered(i),
                    sounds::SOUNDS[i].to_string(),
                    *repeat,
                ),
                None => {
                    let name = name.strip_suffix(".wav").unwrap_or(name);
                    (SlideSound::File, name.to_string(), *repeat)
                }
            },
        };
        SlideChangeState {
            offered: offered(),
            at: kind.and_then(place_of),
            any: kind.is_some(),
            sounds: &sounds::SOUNDS,
            sound,
            sound_name,
            repeat,
        }
    }

    pub(super) fn slide_change(
        &mut self,
        command: SlideChangeCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        let now = self.change_state().at;
        match command {
            SlideChangeCommand::None => {
                self.end_preview(window);
                return self.change_transition(|t| t.kind = TransitionKind::None);
            }
            SlideChangeCommand::Kind(i) => {
                let Some(o) = OFFERED.get(i) else {
                    return Ok(());
                };
                // The one it has already keeps its option and time.
                if now.is_none_or(|n| n.0 != i) {
                    self.change_transition(|t| {
                        t.kind = kind_of(o.options[0].1);
                        t.duration = o.time;
                    })?;
                }
            }
            SlideChangeCommand::Option(option) => {
                let key = now.and_then(|(i, _)| OFFERED[i].options.get(option));
                let Some((_, key)) = key else {
                    return Ok(());
                };
                self.change_transition(|t| t.kind = kind_of(key))?;
            }
            SlideChangeCommand::Preview => {}
            SlideChangeCommand::Sound(sound) => return self.slide_sound(sound, window, cx),
            SlideChangeCommand::Repeat(on) => {
                return self.change_transition(|t| {
                    if let Some(TransitionSound::Play { repeat, .. }) = &mut t.sound {
                        *repeat = on;
                    }
                });
            }
        }
        self.begin_preview(window, cx);
        Ok(())
    }

    fn slide_sound(
        &mut self,
        sound: SlideSound,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        let new = match sound {
            SlideSound::None => None,
            SlideSound::Stop => Some(TransitionSound::Stop),
            SlideSound::Offered(i) => Some(self.editor.offered_sound(i)?),
            SlideSound::File => {
                self.pick_sound(window, cx);
                return Ok(());
            }
        };
        self.set_sound(new)?;
        self.hear(cx);
        Ok(())
    }

    /// Another sound goes on starting over if the one before did.
    fn set_sound(&mut self, mut new: Option<TransitionSound>) -> Result<(), SlideError> {
        self.change_transition(|t| {
            if let Some(TransitionSound::Play { repeat: old, .. }) = &t.sound
                && let Some(TransitionSound::Play { repeat, .. }) = &mut new
            {
                *repeat = *old;
            }
            t.sound = new;
        })
    }

    fn pick_sound(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose a sound".into()),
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
            let name = path.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            // A video chosen by mistake is not read whole.
            let bytes = cx.background_executor().spawn(async move {
                let size = std::fs::metadata(&path).ok()?.len();
                let fits = size <= sounds::LARGEST as u64;
                fits.then(|| std::fs::read(&path).ok())?
            });
            let bytes = bytes.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                match this.editor.sound(bytes, &name) {
                    Ok(sound) => {
                        let _ = this.set_sound(Some(sound));
                        this.hear(cx);
                    }
                    Err(_) => {
                        let detail = format!(
                            "{name} is not a sound a slide can come with. WAV files up to 32 MB work."
                        );
                        let _answer = window.prompt(
                            PromptLevel::Info,
                            "The sound could not be used",
                            Some(&detail),
                            &["OK"],
                            cx,
                        );
                    }
                }
                this.changed(window, cx);
            });
        })
        .detach();
    }

    fn begin_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_preview(window);
        let Some(t) = self.editor.transition() else {
            return;
        };
        let Some(key) = key_of(&t.kind) else { return };
        let long = Duration::from_millis(u64::from(t.duration.clamp(1, 60_000)));
        if cx.reduce_motion() {
            return;
        }
        self.hear(cx);
        let at = self.editor.current();
        let morph = By::of(&key).and_then(|by| self.morph_player(at, by, window));
        let stills = match morph {
            Some(_) => Stills::default(),
            None => Stills::of(&key, |new, part| {
                self.still(if new { at } else { at.checked_sub(1)? }, part, window)
            }),
        };
        self.preview = Some(Preview {
            key,
            stills,
            morph,
            begun: Instant::now(),
            long,
            chance: at as u64,
        });
        cx.notify();
    }

    /// Morph from the slide before this one.
    fn morph_player(&mut self, at: usize, by: By, window: &Window) -> Option<Player> {
        let scale = self.geometry?.scale * window.scale_factor();
        let morph = self.editor.morph(at.checked_sub(1)?, at, by)?;
        let scale = scale.min((8e6 / (morph.width * morph.height).max(1.0)).sqrt());
        let media = Rc::new(self.editor.presentation().media.clone());
        let mut painter = Painter::new(GlyphMode::Atlas);
        painter.pictures.at_once = true;
        let painter = Rc::new(RefCell::new(painter));
        Some(Player::new(morph, media, painter, scale))
    }

    fn still(&mut self, slide: usize, part: Part, window: &Window) -> Option<Canvas> {
        let scale = self.geometry?.scale * window.scale_factor();
        let scene = self.editor.scene(slide)?;
        // Twice a full screen is enough, however large the slide is shown.
        let scale = scale.min((8e6 / (scene.width * scene.height)).sqrt());
        let area = Area {
            left: 0,
            top: 0,
            width: (scene.width * scale).ceil() as usize,
            height: (scene.height * scale).ceil() as usize,
        };
        let first = scene.parts.first().map_or(scene.items.len(), |p| p.1.start);
        let (items, below) = match part {
            Part::All => (&scene.items[..], 0xFFFFFFFF),
            Part::Ground => (&scene.items[..first], 0xFFFFFFFF),
            Part::Content => (&scene.items[first..], 0),
        };
        let media = Some(&self.editor.presentation().media);
        let with = (self.editor.shaper(), media);
        let below = ed_render::Color(below);
        Some(self.painter.drawn_on(items, scale, area, below, with))
    }

    pub(super) fn end_preview(&mut self, window: &mut Window) {
        if let Some(p) = self.preview.take() {
            p.stills.drop_from(window);
            if let Some(player) = p.morph {
                player.drop_from(window);
            }
        }
    }

    pub(super) fn render_preview(&mut self, window: &mut Window) -> Option<Div> {
        let p = self.preview.as_mut()?;
        let k = p.begun.elapsed().as_secs_f32() / p.long.as_secs_f32();
        if k >= 1.0 {
            self.end_preview(window);
            return None;
        }
        window.request_animation_frame();
        let g = self.geometry?;
        // Only over what shows the slide, not over the strip beside it.
        let (c, s) = (g.canvas, g.slide);
        let page = div()
            .absolute()
            .left(px(s.x - c.x))
            .top(px(s.y - c.y))
            .w(px(s.w))
            .h(px(s.h))
            .bg(gpui::black())
            .children(match &mut p.morph {
                Some(player) => player.layers(k),
                None => layers(&p.key, k, (s.w, s.h), p.chance, &p.stills, window),
            });
        let seen = div().absolute().overflow_hidden();
        Some(
            seen.left(px(c.x))
                .top(px(c.y))
                .w(px(c.w))
                .h(px(c.h))
                .child(page),
        )
    }
}
