//! Transitions: the list for the ribbon, choosing one, and showing it once
//! on the slide in the editor.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use ed_model::slides::{SlideError, TransitionKind};
use ed_slides::transitions::picture;
use ed_slides::transitions_list::{OFFERED, key_of, kind_of, place_of};
use ed_ui::actions::{LatePicture, OfferedChange, SlideChangeCommand, SlideChangeState};
use gpui::{Context, Div, RenderImage, Window, div, prelude::*, px};

use super::SlidesView;
use crate::canvas::{Area, Canvas};
use crate::show::change::{Stills, layers};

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
    begun: Instant,
    long: Duration,
    chance: u64,
}

impl SlidesView {
    pub(super) fn change_state(&self) -> SlideChangeState {
        let kind = self.editor.transition().map(|t| &t.kind);
        let kind = kind.filter(|k| **k != TransitionKind::None);
        SlideChangeState {
            offered: offered(),
            at: kind.and_then(place_of),
            any: kind.is_some(),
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
        }
        self.begin_preview(window, cx);
        Ok(())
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
        let at = self.editor.current();
        let stills = Stills {
            old: at.checked_sub(1).and_then(|i| self.still(i, window)),
            new: self.still(at, window),
        };
        self.preview = Some(Preview {
            key,
            stills,
            begun: Instant::now(),
            long,
            chance: at as u64,
        });
        cx.notify();
    }

    fn still(
        &mut self,
        slide: usize,
        window: &Window,
    ) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let scale = self.geometry?.scale * window.scale_factor();
        let scene = self.editor.scene(slide)?;
        // Twice a full screen is enough, however large the slide is shown.
        let scale = scale.min((8e6 / (scene.width * scene.height)).sqrt());
        let size = (
            (scene.width * scale).ceil() as usize,
            (scene.height * scale).ceil() as usize,
        );
        let media = Some(&self.editor.presentation().media);
        let with = (self.editor.shaper(), media);
        let white = ed_render::Color(0xFFFFFFFF);
        self.painter.still(&scene.items, scale, size, white, with)
    }

    pub(super) fn end_preview(&mut self, window: &mut Window) {
        if let Some(p) = self.preview.take() {
            p.stills.drop_from(window);
        }
    }

    pub(super) fn render_preview(&mut self, window: &mut Window) -> Option<Div> {
        let p = self.preview.as_ref()?;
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
            .children(layers(&p.key, k, (s.w, s.h), p.chance, &p.stills));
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
