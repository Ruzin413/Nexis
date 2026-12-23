//! Paints a transition: pieces of the pictures of two slides.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use ed_slides::content::{grounds, keeps_ground, sheets};
use ed_slides::transitions::{Key, Of, Piece, pieces};
use gpui::{
    Bounds, ContentMask, Corners, Div, Pixels, RenderImage, Window, div, fill, point, prelude::*,
    px, rgb, rgba, size,
};

use super::fit;
use super::times::Times;
use super::warp::Leaning;
use crate::canvas::Canvas;

/// What to draw of a slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    All,
    /// What is behind the slide's own shapes.
    Ground,
    /// These shapes, on nothing.
    Content,
}

/// The two slides as they were when the change began.
#[derive(Clone, Default)]
pub struct Stills {
    /// `None` is black, or nothing over the grounds.
    old: Option<Arc<RenderImage>>,
    new: Option<Arc<RenderImage>>,
    grounds: [Option<Arc<RenderImage>>; 2],
    leaning: Option<Rc<Leaners>>,
    /// The content in black, to make it darker.
    dark: [Option<Arc<RenderImage>>; 2],
    key: String,
    times: Rc<RefCell<Times>>,
}

/// The same content, all of it black.
fn darkened(c: &Canvas) -> Canvas {
    let mut out = Canvas::new(c.area, ed_render::Color(0));
    for (p, own) in out.pixels.iter_mut().zip(&c.pixels) {
        p[3] = own[3];
    }
    out
}

/// The content of slides that lean in space.
struct Leaners {
    of: [Option<Leaning>; 2],
    /// The pictures of the last frame.
    passing: RefCell<Vec<Arc<RenderImage>>>,
}

impl Stills {
    /// What the transition `key` needs. `draw` draws a slide, the old one
    /// or with `true` the new one.
    pub fn of(key: &str, mut draw: impl FnMut(bool, Part) -> Option<Canvas>) -> Stills {
        let image = |c: Option<Canvas>| c.and_then(|c| c.image());
        let none = Stills {
            key: key.to_string(),
            ..Stills::default()
        };
        if !keeps_ground(key) {
            return Stills {
                old: image(draw(false, Part::All)),
                new: image(draw(true, Part::All)),
                ..none
            };
        }
        let grounds = [false, true].map(|new| image(draw(new, Part::Ground)));
        let [old, new] = [false, true].map(|new| draw(new, Part::Content));
        let name = Key::new(key).name;
        if name == "ferris" {
            let leaning = Leaners {
                of: [old, new].map(|c| c.map(Leaning::new)),
                passing: RefCell::default(),
            };
            return Stills {
                grounds,
                leaning: Some(Rc::new(leaning)),
                ..none
            };
        }
        let dark = [&old, &new].map(|c| {
            let c = c.as_ref().filter(|_| name == "prism");
            c.and_then(|c| darkened(c).image())
        });
        Stills {
            dark,
            old: image(old),
            new: image(new),
            grounds,
            ..none
        }
    }

    /// Frees what the window keeps of them.
    pub fn drop_from(self, window: &mut Window) {
        self.times.borrow().tell(&self.key);
        let passing = self.leaning.iter().flat_map(|l| l.passing.take());
        let all = [self.old, self.new]
            .into_iter()
            .chain(self.grounds)
            .chain(self.dark);
        for image in all.flatten().chain(passing) {
            window.drop_image(image).ok();
        }
    }
}

/// `r` in fractions of `of`.
pub fn within(of: Bounds<Pixels>, r: ed_render::Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(
            of.origin.x + of.size.width * r.x,
            of.origin.y + of.size.height * r.y,
        ),
        size(of.size.width * r.w, of.size.height * r.h),
    )
}

/// Where the whole picture lies when its part `from` fills `to`.
pub fn whole_of(from: ed_render::Rect, to: ed_render::Rect) -> ed_render::Rect {
    let (sx, sy) = (to.w / from.w.max(1e-6), to.h / from.h.max(1e-6));
    ed_render::Rect::new(to.x - from.x * sx, to.y - from.y * sy, sx, sy)
}

fn paint(piece: &Piece, stills: &Stills, page: Bounds<Pixels>, window: &mut Window) {
    let to = within(page, piece.to);
    let image = match piece.of {
        Of::Old => stills.old.as_ref(),
        Of::New => stills.new.as_ref(),
        Of::OldGround => stills.grounds[0].as_ref(),
        Of::NewGround => stills.grounds[1].as_ref(),
        Of::OldDark => stills.dark[0].as_ref(),
        Of::NewDark => stills.dark[1].as_ref(),
        Of::Color(c) => {
            window.paint_quad(fill(to, rgb(c)));
            None
        }
    };
    if let Some(image) = image {
        let whole = within(page, whole_of(piece.from, piece.to));
        window
            .paint_image(to, whole, Corners::default(), image.clone(), 0, false)
            .ok();
    } else if !matches!(piece.of, Of::Color(_)) && stills.grounds[1].is_none() {
        window.paint_quad(fill(to, rgb(0)));
    }
    if piece.shade > 0.0 {
        let dark = (piece.shade.min(1.0) * 255.0) as u32;
        window.paint_quad(fill(to, rgba(dark)));
    }
}

/// The transition `key` at `k` from 0 to 1, for a page this wide and high,
/// fitted into the parent.
pub fn layers(
    key: &str,
    k: f32,
    page: (f32, f32),
    chance: u64,
    stills: &Stills,
    window: &mut Window,
) -> Vec<Div> {
    stills.times.borrow_mut().frame();
    let Some(leaning) = &stills.leaning else {
        return painted(
            pieces(key, k, page.0 / page.1.max(1.0), chance),
            page,
            stills,
        );
    };
    for image in leaning.passing.take() {
        window.drop_image(image).ok();
    }
    let mut out = painted(grounds(key, k), page, stills);
    for sheet in sheets(key, k, page.0 / page.1.max(1.0)) {
        let new = sheet.of == Of::New;
        let Some(own) = &leaning.of[usize::from(new)] else {
            continue;
        };
        for (image, to) in own.at(&sheet.map()) {
            leaning.passing.borrow_mut().push(image.clone());
            let one = Stills {
                old: Some(image),
                grounds: stills.grounds.clone(),
                ..Stills::default()
            };
            let piece = Piece {
                of: Of::Old,
                from: ed_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                to,
                alpha: sheet.alpha,
                shade: 0.0,
            };
            out.extend(painted(vec![piece], page, &one));
        }
    }
    out
}

/// Pieces from back to front as layers.
fn painted(mut all: Vec<Piece>, page: (f32, f32), stills: &Stills) -> Vec<Div> {
    all.retain(|p| p.alpha > 0.0 && p.to.w > 0.0 && p.to.h > 0.0);
    // What is see-through to the same degree is one layer.
    all.chunk_by(|a, b| a.alpha == b.alpha)
        .map(|run| {
            let (run, stills) = (run.to_vec(), stills.clone());
            let alpha = run[0].alpha;
            let painted = gpui::canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                    let (s, corner) = fit(w, h, page.0, page.1);
                    let page = Bounds::new(
                        point(b.origin.x + px(corner.x), b.origin.y + px(corner.y)),
                        size(px(page.0 * s), px(page.1 * s)),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: page }), |window| {
                        for piece in &run {
                            paint(piece, &stills, page, window);
                        }
                    });
                },
            );
            let layer = div().absolute().size_full().opacity(alpha);
            layer.child(painted.size_full())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Area;
    use ed_render::Rect;

    #[test]
    fn a_part_is_where_it_belongs_in_the_whole() {
        let from = Rect::new(0.5, 0.25, 0.25, 0.5);
        // In place it is the page itself.
        assert_eq!(whole_of(from, from), Rect::new(0.0, 0.0, 1.0, 1.0));
        // Twice as large, its corner in the corner.
        let to = Rect::new(0.0, 0.0, 0.5, 1.0);
        assert_eq!(whole_of(from, to), Rect::new(-1.0, -0.5, 2.0, 2.0));
    }

    /// The sixteen filmed changes, 960 by 540 pixels, to be laid beside the
    /// video.
    #[test]
    fn the_filmed_changes_look_as_in_powerpoint() {
        use ed_slides::Renderer;
        use ed_slides::transitions_list::key_of;
        let bytes = include_bytes!("../../../slides/tests/data/content.pptx");
        let (p, _) = ed_pptx::open(bytes).unwrap();
        let mut r = Renderer::new(ed_text::TextShaper::bundled().unwrap());
        let mut painter = crate::paint::Painter::new(crate::options::GlyphMode::Atlas);
        let area = Area {
            left: 0,
            top: 0,
            width: 960,
            height: 540,
        };
        let mut drawn = |n: usize, content: bool| {
            let scene = r.scene(&p, p.slide_ids()[n]).unwrap();
            let first = scene.parts[0].1.start;
            let (items, below) = match content {
                true => (&scene.items[first..], 0),
                false => (&scene.items[..first], 0xFF),
            };
            let with = (r.shaper(), Some(&p.media));
            painter.drawn_on(items, 0.75, area, ed_render::Color(below), with)
        };
        let over = |out: &mut Canvas, top: &Canvas, alpha: f32| {
            for (p, t) in out.pixels.iter_mut().zip(&top.pixels) {
                let a = f32::from(t[3]) / 255.0 * alpha;
                *p = std::array::from_fn(|i| {
                    (f32::from(p[i]) * (1.0 - a) + f32::from(t[i]) * alpha).round() as u8
                });
            }
        };
        let folder = std::env::var_os("NEXIS_TEMPLATES").map(std::path::PathBuf::from);
        for n in 1..=16 {
            let slide = p.slide(p.slide_ids()[n]).unwrap();
            let key = key_of(&slide.transition.as_ref().unwrap().kind).unwrap();
            assert!(keeps_ground(&key), "{key}");
            let below = [drawn(n - 1, false), drawn(n, false)];
            let content = [drawn(n - 1, true), drawn(n, true)];
            for (i, k) in [0.1, 0.25, 0.5, 0.75, 0.9].into_iter().enumerate() {
                let mut out = Canvas::new(area, ed_render::Color(0xFF));
                for g in grounds(&key, k) {
                    over(
                        &mut out,
                        &below[usize::from(g.of == Of::NewGround)],
                        g.alpha,
                    );
                }
                for s in sheets(&key, k, 16.0 / 9.0) {
                    let own = &content[usize::from(s.of == Of::New)];
                    let mut half = Canvas::new(area, ed_render::Color(0));
                    let from =
                        (s.part.x * 960.0) as usize..((s.part.x + s.part.w) * 960.0) as usize;
                    let rows =
                        (s.part.y * 540.0) as usize..((s.part.y + s.part.h) * 540.0) as usize;
                    for y in rows {
                        for x in from.clone() {
                            let mut dot = own.pixels[y * 960 + x];
                            for c in &mut dot[..3] {
                                *c = (f32::from(*c) * (1.0 - s.shade)) as u8;
                            }
                            half.pixels[y * 960 + x] = dot;
                        }
                    }
                    let top = super::super::warp::warped(&half, &s.map(), (960, 540), area);
                    over(&mut out, &top, s.alpha);
                }
                if let Some(folder) = &folder {
                    let folder = folder.join("content");
                    std::fs::create_dir_all(&folder).unwrap();
                    let file = ed_slides::png::png(960, 540, out.pixels.as_flattened(), true);
                    std::fs::write(folder.join(format!("{}-{i}.png", n - 1)), file).unwrap();
                }
            }
        }
    }
}
