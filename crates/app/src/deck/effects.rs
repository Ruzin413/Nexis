//! Animations: the list for the ribbon with its pictures, the commands of
//! the tab, and playing the slide's effects in the editor.

use std::sync::{Arc, LazyLock};
use std::time::Instant;

use ed_model::slides::{Animation, AnimationKind, FOREVER, ShapeId, SlideError};
use ed_pptx::effects::{Act, Preset, effect, markup};
use ed_render::Rect;
use ed_slides::effects_list::{offered, place_of};
use ed_slides::transitions::{Of, pieces};
use ed_slides::{Playback, Shown, Tint, moves, tinted};
use ed_ui::actions::{LatePicture, OfferedEffect, SlideEffectCommand, SlideEffectState};
use gpui::{Context, Div, RenderImage, Window, div, prelude::*, px};

use super::SlidesView;
use crate::canvas::{Area, Canvas};
use crate::show::moved::{Moved, turned};

/// Pixels of a picture in the gallery, and the shape on it.
const SMALL: (usize, usize) = (112, 68);
const SHAPE: Rect = Rect {
    x: 38.0,
    y: 20.0,
    w: 36.0,
    h: 28.0,
};
const PAPER: [u8; 4] = [255, 255, 255, 255];
const GHOST: [u8; 4] = [226, 226, 226, 255];

fn over(below: &mut [u8; 4], above: [u8; 4], alpha: f32) {
    let a = alpha * f32::from(above[3]) / 255.0;
    for (b, c) in below.iter_mut().zip(above).take(3) {
        *b = (f32::from(*b) + (f32::from(c) - f32::from(*b)) * a).round() as u8;
    }
}

/// How an effect looks part of the way.
fn picture(preset: Preset) -> Option<Arc<RenderImage>> {
    let color: u32 = match preset.0 {
        "entr" => 0x2E8B57,
        "exit" => 0xC0392B,
        "emph" => 0xE0A100,
        _ => 0x2F6FBF,
    };
    let area = |r: Rect| Area::around(r);
    let whole = Rect::new(0.0, 0.0, SMALL.0 as f32, SMALL.1 as f32);
    let mut out = Canvas::new(area(whole), ed_render::Color(0));
    out.pixels.fill(PAPER);
    let e = effect(markup(preset)?)?;
    let mut dot = |x: i32, y: i32, c: [u8; 4], alpha: f32| {
        if x >= 0 && y >= 0 && (x as usize) < SMALL.0 && (y as usize) < SMALL.1 {
            over(&mut out.pixels[y as usize * SMALL.0 + x as usize], c, alpha);
        }
    };
    let [_, r, g, b] = color.to_be_bytes();
    if let Some(Act::Path(points)) = e.tracks.first().map(|t| &t.act)
        && preset.0 == "path"
    {
        // The line itself, as large as fits.
        let (mut least, mut most) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
        for p in points {
            least = (least.0.min(p.0), least.1.min(p.1));
            most = (most.0.max(p.0), most.1.max(p.1));
        }
        let (w, h) = ((most.0 - least.0) * 16.0, (most.1 - least.1) * 9.0);
        let s = (88.0 / w.max(1e-3)).min(48.0 / h.max(1e-3));
        let at = |p: (f32, f32)| {
            (
                56.0 + ((p.0 - least.0) * 16.0 - w / 2.0) * s,
                34.0 + ((p.1 - least.1) * 9.0 - h / 2.0) * s,
            )
        };
        for (i, w) in points.windows(2).enumerate() {
            let (a, b2) = (at(w[0]), at(w[1]));
            let n = ((b2.0 - a.0).hypot(b2.1 - a.1) * 2.0).ceil().max(1.0) as usize;
            for k in 0..=n {
                let k = k as f32 / n as f32;
                let (x, y) = (a.0 + (b2.0 - a.0) * k, a.1 + (b2.1 - a.1) * k);
                // Its beginning is a dot.
                let wide = if i == 0 && k == 0.0 { 5 } else { 1 };
                for dy in -wide..=wide {
                    for dx in -wide..=wide {
                        if dx * dx + dy * dy <= wide * wide {
                            dot(x as i32 + dx, y as i32 + dy, [r, g, b, 255], 1.0);
                        }
                    }
                }
            }
        }
        return out.image();
    }
    let shape = area(SHAPE);
    for y in shape.top..shape.top + shape.height as i32 {
        for x in shape.left..shape.left + shape.width as i32 {
            dot(x, y, GHOST, 1.0);
        }
    }
    let mut s = Shown::default();
    let mut seen = preset.0 != "entr";
    let (rgb, size) = (|_: &_| 0x7B2FBF, (whole.w, whole.h));
    // Those that only appear are there, those that go nearly gone.
    let ms = match preset {
        ("entr", 1, _) => e.long,
        ("emph", ..) => e.long / 2 + 1,
        _ => (e.long as f32 * 0.55) as u32,
    };
    moves::play(&e, (ms, e.long), SHAPE, size, &rgb, &mut s, &mut seen);
    if preset.0 == "emph" && s == Shown::default() {
        s.tints[0] = Some((Tint::By(0.0, 0.0, 0.25), 1.0));
    }
    if preset == ("exit", 1, 0) {
        s.alpha = 0.0;
    }
    if preset.0 == "emph" && (!seen || s.alpha < 0.4) {
        // Gone for a moment: half there says it better than nothing.
        s.alpha = 0.4;
    }
    let tint = s.tints.iter().flatten().next();
    let [_, r, g, b] = tint.map_or(color, |t| tinted(color, *t)).to_be_bytes();
    let mut own = Canvas::new(shape, ed_render::Color(0));
    own.pixels.fill([0, 0, 0, 0]);
    let cells = match s.mask {
        Some((mask, k)) => pieces(mask, k, SHAPE.w / SHAPE.h, 0),
        None => pieces("fade", 1.0, SHAPE.w / SHAPE.h, 0),
    };
    for p in cells.iter().filter(|p| p.of == Of::New && p.alpha > 0.0) {
        for (i, pixel) in own.pixels.iter_mut().enumerate() {
            let x = ((i % shape.width) as f32 + 0.5) / shape.width as f32;
            let y = ((i / shape.width) as f32 + 0.5) / shape.height as f32;
            let to = p.to;
            if x >= to.x && x < to.x + to.w && y >= to.y && y < to.y + to.h {
                // A mark in a corner shows how it is turned.
                let from = (
                    p.from.x + (x - to.x) / to.w * p.from.w,
                    p.from.y + (y - to.y) / to.h * p.from.h,
                );
                let light = from.0 < 0.3 && from.1 < 0.35;
                let c = if light { [255, 255, 255] } else { [r, g, b] };
                let a = p.alpha.clamp(0.0, 1.0);
                let part = |v: u8| (f32::from(v) * a) as u8;
                *pixel = [part(c[0]), part(c[1]), part(c[2]), (255.0 * a) as u8];
            }
        }
    }
    let center = (SHAPE.x + SHAPE.w / 2.0, SHAPE.y + SHAPE.h / 2.0);
    // Large ones would hide where they come from.
    (s.sx, s.sy) = (s.sx.clamp(-1.8, 1.8), s.sy.clamp(-1.8, 1.8));
    let own = turned(&own, center, &s);
    for (i, c) in own.pixels.iter().enumerate() {
        if c[3] > 0 {
            let x = own.area.left + (i % own.area.width) as i32 + s.dx.round() as i32;
            let y = own.area.top + (i / own.area.width) as i32 + s.dy.round() as i32;
            let full = |v: u8| (u32::from(v) * 255 / u32::from(c[3])).min(255) as u8;
            let c = [full(c[0]), full(c[1]), full(c[2]), c[3]];
            dot(x, y, c, s.alpha);
        }
    }
    out.image()
}

fn list() -> &'static [OfferedEffect] {
    static ALL: LazyLock<Vec<OfferedEffect>> = LazyLock::new(|| {
        let one = |o: &'static ed_slides::effects_list::OfferedEffect| OfferedEffect {
            name: o.name,
            group: o.group,
            options: o.options().map(|x| x.0).collect(),
            picture: LatePicture::new(Box::new(move || o.preset(0).and_then(picture))),
        };
        offered().iter().map(one).collect()
    });
    &ALL
}

/// Draws the gallery's pictures, so that it opens at once.
pub(super) fn draw_pictures() {
    for o in list() {
        LazyLock::force(&o.picture);
    }
}

/// The slide's effects, playing in the editor.
pub(super) struct Playing {
    playback: Playback,
    /// The slide's effects when it began: other ones end it.
    of: Vec<Animation>,
    slide: usize,
    moved: Moved,
    step: usize,
    /// When the step began.
    since: Instant,
}

/// Milliseconds between two clicks nobody makes.
const PAUSE: u32 = 400;

impl SlidesView {
    pub(super) fn effect_state(&self) -> SlideEffectState {
        let e = &self.editor;
        let now = e.current_animation().map(|i| &e.animations()[i]);
        SlideEffectState {
            offered: list(),
            at: now.and_then(place_of),
            delay: now.map_or(0, |a| a.delay),
            repeat: match now.map_or(1000, |a| a.repeat) {
                FOREVER => None,
                n => Some(n as f32 / 1000.0),
            },
            back: now.is_some_and(|a| a.back),
            any: !e.listed_animations().is_empty(),
            painting: self.effects_taken.is_some(),
            trigger: now.and_then(|a| a.trigger).map(|id| id.0),
            shapes: now.map_or(Vec::new(), |_| {
                let slide = e.current_slide().and_then(|s| e.presentation().slide(s));
                let shapes = slide.map_or(&[][..], |s| &s.shapes);
                shapes.iter().map(|s| (s.id.0, s.name.clone())).collect()
            }),
        }
    }

    pub(super) fn slide_effect(
        &mut self,
        command: SlideEffectCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        let now = self.editor.current_animation();
        let before = self.editor.animations().to_vec();
        let time = |view: &mut Self, label: &str, change: &dyn Fn(&mut Animation)| match now {
            Some(i) => view.editor.time_effect(i, label, change),
            None => Ok(()),
        };
        match command {
            SlideEffectCommand::Choose(i) | SlideEffectCommand::Add(i) => {
                let Some(preset) = offered().get(i).and_then(|o| o.preset(0)) else {
                    return Ok(());
                };
                if matches!(command, SlideEffectCommand::Add(_)) {
                    self.editor.add_effect(preset)?;
                } else {
                    self.editor.choose_effect(preset)?;
                }
                self.play_new_effects(&before, window, cx);
                Ok(())
            }
            SlideEffectCommand::Option(option) => {
                let Some(i) = now else { return Ok(()) };
                let place = place_of(&self.editor.animations()[i]);
                let preset = place.and_then(|(at, _)| offered()[at].preset(option));
                if let Some(preset) = preset {
                    self.editor.set_effect_option(i, preset)?;
                    self.play_new_effects(&before, window, cx);
                }
                Ok(())
            }
            SlideEffectCommand::Delay(ms) => time(self, "Animation Delay", &|a| a.delay = ms),
            SlideEffectCommand::Repeat(n) => time(self, "Repeat Animation", &|a| {
                a.repeat = n.map_or(FOREVER, |n| n.saturating_mul(1000));
            }),
            SlideEffectCommand::Back(on) => time(self, "Animation Goes Back", &|a| a.back = on),
            SlideEffectCommand::Earlier => self.editor.nudge_animation(false),
            SlideEffectCommand::Later => self.editor.nudge_animation(true),
            SlideEffectCommand::Trigger(shape) => {
                self.editor.set_animation_trigger(shape.map(ShapeId))
            }
            SlideEffectCommand::Painter => {
                self.effects_taken = match self.effects_taken {
                    Some(_) => None,
                    None => Some(self.editor.copy_animations()).filter(|a| !a.is_empty()),
                };
                Ok(())
            }
            SlideEffectCommand::Preview => {
                self.play_effects(None, window, cx);
                Ok(())
            }
        }
    }

    /// Plays the effects that were not there before, or else the current one.
    fn play_new_effects(
        &mut self,
        before: &[Animation],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.editor.animations().iter().enumerate();
        let new = now.filter(|(_, a)| !before.contains(a)).map(|(i, _)| i);
        let mut new: Vec<usize> = new.collect();
        if new.is_empty() {
            new.extend(self.editor.current_animation());
        }
        self.play_effects(Some(new), window, cx);
    }

    /// Plays all effects of the slide, or those at these places in its list.
    fn play_effects(
        &mut self,
        only: Option<Vec<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_effects(window);
        let at = self.editor.current();
        let (Some(id), Some(scene)) = (self.editor.current_slide(), self.editor.scene(at)) else {
            return;
        };
        if cx.reduce_motion() {
            return;
        }
        let pres = self.editor.presentation();
        let playback = match only {
            Some(effects) => Playback::only(pres, id, &scene, &effects),
            None => Playback::all(pres, id, &scene),
        };
        self.playing = Some(Playing {
            playback,
            of: self.editor.animations().to_vec(),
            slide: at,
            moved: Moved::default(),
            step: 0,
            since: Instant::now(),
        });
        cx.notify();
    }

    pub(super) fn stop_effects(&mut self, window: &mut Window) {
        if let Some(p) = self.playing.take() {
            p.moved.drop_from(window);
        }
    }

    pub(super) fn render_playing(&mut self, window: &mut Window) -> Option<Div> {
        let mut p = self.playing.take()?;
        let g = self.geometry?;
        if p.of != self.editor.animations() {
            p.moved.drop_from(window);
            return None;
        }
        let mut ms = p.since.elapsed().as_millis() as u32;
        let long = |p: &Playing, step| match p.playback.length(step) {
            0 if step == 0 => 0,
            long => long + PAUSE,
        };
        while ms >= long(&p, p.step) {
            ms -= long(&p, p.step);
            p.step += 1;
            p.since = Instant::now() - std::time::Duration::from_millis(ms.into());
            if p.step > p.playback.clicks() {
                p.moved.drop_from(window);
                return None;
            }
        }
        window.request_animation_frame();
        p.moved.next_frame(window);
        let scene = self.editor.scene(p.slide)?;
        let slide = self
            .editor
            .presentation()
            .slide_ids()
            .get(p.slide)
            .copied()?;
        let scale = g.scale * window.scale_factor();
        let mut layers = Vec::new();
        for (range, shown) in p.playback.parts(&scene, p.step, ms) {
            let media = Some(&self.editor.presentation().media);
            let with = (self.editor.shaper(), media);
            let part = (slide, range);
            let painter = &mut self.painter;
            layers.extend(p.moved.part(part, &shown, &scene, scale, painter, with));
        }
        self.playing = Some(p);
        let (c, s) = (g.canvas, g.slide);
        let page = div()
            .absolute()
            .left(px(s.x - c.x))
            .top(px(s.y - c.y))
            .w(px(s.w))
            .h(px(s.h))
            .bg(gpui::white())
            .children(layers);
        let seen = div().absolute().overflow_hidden();
        Some(
            seen.left(px(c.x))
                .top(px(c.y))
                .w(px(c.w))
                .h(px(c.h))
                .child(page),
        )
    }

    /// Gives the taken effects to what was just clicked.
    pub(super) fn paint_effects(&mut self) -> Option<Result<(), SlideError>> {
        let taken = self.effects_taken.take()?;
        Some(self.editor.paste_animations(&taken))
    }
}

/// What the pane calls an effect.
pub(super) fn name_of(a: &Animation) -> String {
    match place_of(a).map(|(i, option)| (&offered()[i], option)) {
        Some((o, option)) => match o.options().nth(option) {
            Some((name, _)) if !name.is_empty() => format!("{}, {name}", o.name),
            _ => o.name.to_string(),
        },
        None => match &a.effect {
            ed_model::slides::AnimationEffect::Other { name, .. } => name.clone(),
            _ if a.kind == AnimationKind::Exit => "Goes away".into(),
            _ => "Appears".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_has_a_picture() {
        for o in list() {
            assert!(o.picture.is_some(), "{}", o.name);
        }
    }
}
