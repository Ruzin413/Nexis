//! Plays Morph. What only moves is drawn once, before it begins; a frame
//! moves those pictures and draws the few outlines that change.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ed_model::doc::Media;
use ed_render::{Affine, Color, DisplayList, Item, Rect, Scale};
use ed_slides::morph::{Morph, Seen, What};
use ed_text::FakeShaper;
use gpui::{
    Bounds, ContentMask, Corners, Div, RenderImage, Window, div, point, prelude::*, px, size,
};

use super::fit;
use crate::canvas::{Area, Canvas};
use crate::paint::Painter;

/// A picture is drawn anew when it gets this much larger.
const STEP: f32 = 1.5;
/// Pixels of one picture, of all of them, and of one that fades into another.
const LARGEST: f32 = 8e6;
const TOGETHER: f32 = 40e6;
const FADING: f32 = 2e6;
const LONGEST: f32 = 8192.0;
/// Moments looked at to know how large everything gets.
const LOOKS: usize = 24;
/// Names a file for the times of the frames, to measure them.
const TIMES: &str = "NEXIS_MORPH_TIMES";
const CLEAR: Color = Color(0);

/// All text is outlines by now, so nothing asks this one.
const LETTERS: FakeShaper = FakeShaper;

/// A picture and the box of the slide it fills.
struct Drawn {
    image: Arc<RenderImage>,
    place: Rect,
}

/// Two pictures with their pixels at the same places. One over the other
/// gives what is between them only where both have something: so each is there
/// a second time in two parts, beside the other one and where that is.
struct Pair {
    /// The picture, beside the other, under the other.
    of: [[Arc<RenderImage>; 3]; 2],
    area: Area,
    /// Pixels their boxes are wide and high.
    size: (f32, f32),
}

/// The parts of `a` beside `b` and where `b` is.
fn split(a: &Canvas, b: &Canvas) -> [Canvas; 2] {
    let part = |inside: bool| {
        let mut out = Canvas::new(a.area, CLEAR);
        for ((p, a), b) in out.pixels.iter_mut().zip(&a.pixels).zip(&b.pixels) {
            if (b[3] > 127) == inside {
                *p = *a;
            }
        }
        out
    };
    [part(false), part(true)]
}

/// Which of the pictures of a pair to paint over each other, and how strong.
fn fading(k: f32) -> [(usize, usize, f32); 3] {
    match k < 0.5 {
        true => [(0, 1, 1.0 - k), (0, 2, 1.0), (1, 0, k)],
        false => [(1, 1, k), (1, 2, 1.0), (0, 0, 1.0 - k)],
    }
}

enum Paint {
    Image(Arc<RenderImage>, Rect),
    Items(Rc<[Item]>),
}

pub struct Player {
    morph: Morph,
    media: Rc<BTreeMap<String, Media>>,
    painter: Rc<RefCell<Painter>>,
    /// Pixels per slide pixel.
    scale: f32,
    /// By the number of the picture and its size.
    drawn: HashMap<(usize, i32), Drawn>,
    pairs: HashMap<[usize; 2], Pair>,
    /// When its frames were made, if somebody wants to know.
    times: Option<Vec<Instant>>,
}

fn level(by: (f32, f32)) -> i32 {
    ((by.0.max(by.1).max(1e-3).ln() / STEP.ln() - 0.02).ceil() as i32).clamp(-8, 6)
}

/// What is equally strong, and the box around each part of it.
struct Run<T> {
    alpha: f32,
    boxes: Vec<Rect>,
    parts: Vec<T>,
}

/// Parts from back to front in as few runs as possible: a part joins an
/// earlier run if nothing painted since then lies where it is.
fn runs<T>(all: impl IntoIterator<Item = (f32, Rect, T)>) -> Vec<Run<T>> {
    let mut runs: Vec<Run<T>> = Vec::new();
    for (alpha, place, part) in all {
        let meets = |r: &Rect| {
            r.x < place.x + place.w
                && place.x < r.x + r.w
                && r.y < place.y + place.h
                && place.y < r.y + r.h
        };
        let mut found = None;
        for (i, run) in runs.iter().enumerate().rev() {
            if run.alpha == alpha {
                found = Some(i);
            }
            if run.boxes.iter().any(meets) {
                break;
            }
        }
        match found {
            Some(i) => {
                runs[i].boxes.push(place);
                runs[i].parts.push(part);
            }
            None => runs.push(Run {
                alpha,
                boxes: vec![place],
                parts: vec![part],
            }),
        }
    }
    runs
}

/// The rectangle of whole pixels as a box of the slide.
fn on_slide(area: Area, scale: f32) -> Rect {
    Rect::new(
        area.left as f32 / scale,
        area.top as f32 / scale,
        area.width as f32 / scale,
        area.height as f32 / scale,
    )
}

impl Player {
    /// Draws all that is needed, `scale` pixels per slide pixel.
    pub fn new(
        morph: Morph,
        media: Rc<BTreeMap<String, Media>>,
        painter: Rc<RefCell<Painter>>,
        scale: f32,
    ) -> Player {
        let mut player = Player {
            morph,
            media,
            painter,
            scale: scale.clamp(0.01, 16.0),
            drawn: HashMap::new(),
            pairs: HashMap::new(),
            times: std::env::var_os(TIMES).map(|_| Vec::new()),
        };
        let mut needed = std::collections::BTreeSet::new();
        for i in 0..=LOOKS {
            for seen in player.morph.at(i as f32 / LOOKS as f32) {
                if let What::Still { still, by, .. } = seen.what {
                    needed.insert((still, level(by)));
                }
            }
        }
        let area = |(still, level): &(usize, i32)| {
            let b = player.morph.stills()[*still].bounds;
            let s = player.scale_for(b, *level);
            b.w * s * b.h * s
        };
        let all: f32 = needed.iter().map(area).sum();
        player.scale *= (TOGETHER / all.max(1.0)).sqrt().min(1.0);
        for (still, level) in needed {
            player.draw(still, level);
        }
        let pairs: Vec<_> = player.morph.mixed().collect();
        for (of, from) in pairs {
            if let Some(pair) = player.pair(of, from) {
                player.pairs.insert(of, pair);
            }
        }
        player
    }

    fn scale_for(&self, bounds: Rect, level: i32) -> f32 {
        (self.scale * STEP.powi(level))
            .min((LARGEST / (bounds.w * bounds.h).max(1e-6)).sqrt())
            .min(LONGEST / bounds.w.max(bounds.h).max(1e-6))
    }

    fn canvas(&self, items: &[Item], map: &Affine, area: Area) -> Canvas {
        let with = (&LETTERS, Some(&*self.media));
        let mut painter = self.painter.borrow_mut();
        painter.drawn_by(items, map, area, CLEAR, with)
    }

    fn draw(&mut self, still: usize, level: i32) -> Option<&Drawn> {
        if !self.drawn.contains_key(&(still, level)) {
            let own = &self.morph.stills()[still];
            let b = own.bounds;
            let s = self.scale_for(b, level);
            let area = Area::around(Rect::new(
                b.x * s - 1.0,
                b.y * s - 1.0,
                b.w * s + 2.0,
                b.h * s + 2.0,
            ));
            let map = Affine([s, 0.0, 0.0, s, 0.0, 0.0]);
            let image = self.canvas(&own.items, &map, area).image()?;
            let place = on_slide(area, s);
            self.drawn.insert((still, level), Drawn { image, place });
        }
        self.drawn.get(&(still, level))
    }

    fn pair(&self, of: [usize; 2], from: [Rect; 2]) -> Option<Pair> {
        let wide = from[0].w.max(from[1].w).max(1.0) * self.scale;
        let high = from[0].h.max(from[1].h).max(1.0) * self.scale;
        // How far each reaches over its box, in its widths and heights.
        let (mut near, mut far) = ((0.0f32, 0.0f32), (1.0f32, 1.0f32));
        for (still, f) in of.iter().zip(&from) {
            let b = self.morph.stills()[*still].bounds;
            let (w, h) = (f.w.max(1.0), f.h.max(1.0));
            near.0 = near.0.min((b.x - f.x) / w).max(-1.0);
            near.1 = near.1.min((b.y - f.y) / h).max(-1.0);
            far.0 = far.0.max((b.x + b.w - f.x) / w).min(2.0);
            far.1 = far.1.max((b.y + b.h - f.y) / h).min(2.0);
        }
        let (w, h) = (far.0 - near.0, far.1 - near.1);
        let less = (FADING / (wide * w * high * h)).sqrt().min(1.0);
        let less = less.min(LONGEST / (wide * w).max(high * h));
        let size = (wide * less, high * less);
        let area = Area::around(Rect::new(
            near.0 * size.0 - 1.0,
            near.1 * size.1 - 1.0,
            w * size.0 + 2.0,
            h * size.1 + 2.0,
        ));
        let draw = |n: usize| {
            let f = from[n];
            let (sx, sy) = (size.0 / f.w.max(1.0), size.1 / f.h.max(1.0));
            let map = Affine([sx, 0.0, 0.0, sy, -f.x * sx, -f.y * sy]);
            self.canvas(&self.morph.stills()[of[n]].items, &map, area)
        };
        let (a, b) = (draw(0), draw(1));
        let [p, q] = split(&a, &b);
        let [r, s] = split(&b, &a);
        let image = |c: Canvas| c.image();
        Some(Pair {
            of: [
                [image(a)?, image(p)?, image(q)?],
                [image(b)?, image(r)?, image(s)?],
            ],
            area,
            size,
        })
    }

    /// What one part of a frame paints, and how strong.
    fn paint(&mut self, Seen { alpha, what }: Seen, out: &mut Vec<(f32, Paint)>) -> Option<()> {
        match what {
            What::Still { still, by, to } => {
                let drawn = self.draw(still, level(by))?;
                let p = drawn.place;
                let place = Rect::new(p.x * by.0 + to.x, p.y * by.1 + to.y, p.w * by.0, p.h * by.1);
                out.push((alpha, Paint::Image(drawn.image.clone(), place)));
            }
            What::Mix { of, to, k, .. } => {
                let pair = self.pairs.get(&of)?;
                let a = pair.area;
                let (sx, sy) = (to.w.max(1.0) / pair.size.0, to.h.max(1.0) / pair.size.1);
                let place = Rect::new(
                    to.x + a.left as f32 * sx,
                    to.y + a.top as f32 * sy,
                    a.width as f32 * sx,
                    a.height as f32 * sy,
                );
                for (side, part, own) in fading(k) {
                    if own > 0.0 {
                        let image = pair.of[side][part].clone();
                        out.push((alpha * own, Paint::Image(image, place)));
                    }
                }
            }
            What::Items(items) => out.push((alpha, Paint::Items(items.into()))),
        }
        Some(())
    }

    /// The frame at `k` of the time, fitted into the parent.
    pub fn layers(&mut self, k: f32) -> Vec<Div> {
        if let Some(times) = &mut self.times {
            times.push(Instant::now());
        }
        let page = (self.morph.width, self.morph.height);
        let mut all = Vec::new();
        for seen in self.morph.at(k) {
            self.paint(seen, &mut all);
        }
        let placed = all.into_iter().filter_map(|(alpha, paint)| {
            let place = match &paint {
                Paint::Image(_, place) => *place,
                Paint::Items(items) => ed_slides::morph::bounds(items)?,
            };
            Some((alpha, place, paint))
        });
        let one = |Run { alpha, parts, .. }: Run<Paint>| {
            let (painter, media) = (self.painter.clone(), self.media.clone());
            let painted = gpui::canvas(
                |_, _, _| {},
                move |b, _, window, cx| {
                    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                    let (s, corner) = fit(w, h, page.0, page.1);
                    let on = |r: Rect| {
                        Bounds::new(
                            point(
                                b.origin.x + px(corner.x + r.x * s),
                                b.origin.y + px(corner.y + r.y * s),
                            ),
                            size(px(r.w * s), px(r.h * s)),
                        )
                    };
                    let bounds = on(Rect::new(0.0, 0.0, page.0, page.1));
                    let to = Scale {
                        s,
                        dx: corner.x,
                        dy: corner.y,
                    };
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        for paint in parts {
                            match paint {
                                Paint::Image(image, place) => {
                                    let at = on(place);
                                    window
                                        .paint_image(at, at, Corners::default(), image, 0, false)
                                        .ok();
                                }
                                Paint::Items(items) => {
                                    let list = DisplayList {
                                        items: to.items(&items),
                                    };
                                    let media = Some(&*media);
                                    let mut painter = painter.borrow_mut();
                                    painter.paint(&list, b.origin, &LETTERS, media, window, cx);
                                }
                            }
                        }
                    });
                },
            );
            let layer = div().absolute().size_full().opacity(alpha);
            layer.child(painted.size_full())
        };
        runs(placed).into_iter().map(one).collect()
    }

    /// Adds how long its frames took to the file that [`TIMES`] names.
    fn tell_times(&self) {
        let (Some(times), Some(file)) = (&self.times, std::env::var_os(TIMES)) else {
            return;
        };
        let mut all: Vec<f32> = times
            .windows(2)
            .map(|w| (w[1] - w[0]).as_secs_f32() * 1000.0)
            .collect();
        all.sort_unstable_by(f32::total_cmp);
        let at = |part: usize| all.get(all.len() * part / 100).copied().unwrap_or(0.0);
        let text = format!(
            "{} frames, {:.0} pixels wide: middle {:.1} ms, of 100 the 95th {:.1}, the 99th {:.1}\n",
            times.len(),
            self.morph.width * self.scale,
            at(50),
            at(95),
            at(99)
        );
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file);
        if let Ok(mut file) = file {
            std::io::Write::write_all(&mut file, text.as_bytes()).ok();
        }
    }

    /// Frees what the window keeps of it.
    pub fn drop_from(self, window: &mut Window) {
        self.tell_times();
        let drawn = self.drawn.into_values().map(|d| d.image);
        let pairs = self.pairs.into_values().flat_map(|p| p.of).flatten();
        for image in drawn.chain(pairs) {
            window.drop_image(image).ok();
        }
    }
}

#[cfg(test)]
#[path = "morphing_tests.rs"]
mod tests;
