//! Videos and sounds on the slide of the show.

use std::ops::Range;
use std::sync::Arc;

use ed_model::slides::{ClipCall, ShapeId, SlideId};
use ed_render::Rect;
use ed_slides::geom::cropped;
use gpui::{ContentMask, Corners, IntoElement, RenderImage, canvas, rgba};

use super::*;

/// A clip on the slide, by the place of its picture in the drawing.
pub(super) struct Film {
    pub range: Range<usize>,
    /// It is not there now.
    pub hidden: bool,
    picture: Option<Arc<RenderImage>>,
    /// What of the slide it fills, and where its whole picture is.
    frame: Rect,
    whole: Rect,
    problem: Option<String>,
}

fn at(area: Bounds<Pixels>, page: (f32, f32), r: Rect) -> Bounds<Pixels> {
    let (w, h) = (area.size.width.as_f32(), area.size.height.as_f32());
    let (scale, corner) = fit(w, h, page.0, page.1);
    let origin = point(
        area.origin.x + px(corner.x + r.x * scale),
        area.origin.y + px(corner.y + r.y * scale),
    );
    Bounds::new(origin, size(px(r.w * scale), px(r.h * scale)))
}

/// A picture on the part `frame` of a slide, or its `whole` when that is
/// cropped.
fn painted(
    image: Arc<RenderImage>,
    page: (f32, f32),
    frame: Rect,
    whole: Rect,
) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let mask = ContentMask {
            bounds: at(bounds, page, frame),
        };
        let to = at(bounds, page, whole);
        window.with_content_mask(Some(mask), |window| {
            window
                .paint_image(to, to, Corners::default(), image, 0, false)
                .ok();
        });
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

impl Film {
    pub fn layer(&self, page: (f32, f32)) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(image) = &self.picture {
            let film = painted(image.clone(), page, self.frame, self.whole);
            out.push(film.into_any_element());
        }
        if let Some(why) = &self.problem {
            let (f, share) = (self.frame, |v: f32, of: f32| relative(v / of.max(1.0)));
            let note = div()
                .absolute()
                .left(share(f.x, page.0))
                .top(share(f.y, page.1))
                .w(share(f.w.max(260.0), page.0))
                .p_2()
                .bg(rgba(0x000000C0))
                .text_color(gpui::white())
                .text_center()
                .child(why.clone());
            out.push(note.into_any_element());
        }
        out
    }
}

impl Show {
    /// Begins and ends what the slide says by now.
    pub(super) fn play_clips(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some((visit, due)) = self.play.calls(now) else {
            return self.clips.stop();
        };
        let sound = self.play.sound();
        self.clips.go(&self.play.pres, visit, sound, &due);
        self.clips.follow();
        self.watch_clips(cx);
    }

    /// Looks after sounds while nothing on the slide moves.
    fn watch_clips(&mut self, cx: &mut Context<Self>) {
        if self._clips.is_some() || !self.clips.any() {
            return;
        }
        self._clips = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = Duration::from_millis(50);
                cx.background_executor().timer(wait).await;
                let goes_on = this.update(cx, |show, cx| {
                    if show.clips.follow() {
                        cx.notify();
                    }
                    if !show.clips.any() {
                        show._clips = None;
                    }
                    show.clips.any()
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    pub(super) fn call_clip(&mut self, shape: ShapeId, cx: &mut Context<Self>) {
        if let Some(slide) = self.play.current() {
            let (pres, call) = (&self.play.pres, ClipCall::Toggle);
            self.clips.call(pres, slide, shape, call);
            self.watch_clips(cx);
            cx.notify();
        }
    }
}

impl ShowWindow {
    /// The clip under a point of the window.
    pub(super) fn clip_at(
        &self,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<ShapeId> {
        let p = self.on_slide(at, cx)?;
        self.show.update(cx, |s, _| match s.blank {
            Some(_) => None,
            None => s.play.clip_at(p, Instant::now()),
        })
    }

    /// The clips of a slide, in the order of its drawing.
    pub(super) fn films(&self, slide: SlideId, cx: &mut Context<Self>) -> Vec<Film> {
        self.show.update(cx, |s, _| {
            let here = s.play.current() == Some(slide);
            let mut out = Vec::new();
            for (id, range, frame, crop) in s.play.clips_of(slide) {
                let shape = s.play.pres.slide(slide).and_then(|x| x.find_shape(id));
                let Some(clip) = shape.and_then(|x| x.clip()) else {
                    continue;
                };
                let clips = Some(&s.clips).filter(|_| here);
                let plays = clips.is_some_and(|c| c.plays(id));
                out.push(Film {
                    range,
                    hidden: clip.hide && !plays,
                    picture: clips.and_then(|c| c.picture(id)).cloned(),
                    frame,
                    whole: cropped(frame, crop),
                    problem: clips.and_then(|c| c.problem(id)),
                });
            }
            out
        })
    }

    /// The video that fills the screen, over everything.
    pub(super) fn whole_film(&self, cx: &mut Context<Self>) -> Option<Div> {
        let image = self.show.read(cx).clips.whole()?.clone();
        let s = image.size(0);
        let page = (s.width.0 as f32, s.height.0 as f32);
        let all = Rect::new(0.0, 0.0, page.0, page.1);
        let film = painted(image, page, all, all);
        Some(div().absolute().size_full().bg(rgb(0)).child(film))
    }

    /// Frees the pictures of videos that are not shown any more.
    pub(super) fn drop_films(&self, window: &mut Window, cx: &mut Context<Self>) {
        let now: Vec<_> = self.show.read(cx).clips.pictures().cloned().collect();
        let before = self.pictures.replace(now.clone());
        for old in before.into_iter().filter(|b| !now.contains(b)) {
            window.drop_image(old).ok();
        }
    }
}
