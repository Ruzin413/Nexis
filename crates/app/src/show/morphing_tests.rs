//! The ten cases that were filmed in PowerPoint, drawn here, and the time a
//! frame takes besides the graphics card.

use std::time::Instant;

use ed_slides::morph::{By, all_there};
use ed_slides::transitions_list::key_of;
use ed_slides::{Renderer, png::png};
use ed_text::TextShaper;

use super::*;

fn player(n: usize, scale: f32) -> Player {
    let bytes = include_bytes!("../../../slides/tests/data/morph.pptx");
    let (p, _) = ed_pptx::open(bytes).unwrap();
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let (old, new) = (p.slide_ids()[2 * n], p.slide_ids()[2 * n + 1]);
    let kind = &p.slide(new).unwrap().transition.as_ref().unwrap().kind;
    let by = By::of(&key_of(kind).unwrap()).unwrap();
    let morph = Morph::new(&mut r, &p, (old, &all_there), (new, &all_there), by).unwrap();
    let mut painter = Painter::new(crate::options::GlyphMode::Atlas);
    painter.pictures.at_once = true;
    let painter = Rc::new(RefCell::new(painter));
    Player::new(morph, Rc::new(p.media.clone()), painter, scale)
}

impl Player {
    /// The whole frame in pixels, as the graphics card would show it.
    fn picture(&self, k: f32) -> Canvas {
        let area = |w: f32, h: f32| Area::around(Rect::new(0.0, 0.0, w, h));
        let s = self.scale;
        let page = area(self.morph.width * s, self.morph.height * s);
        let mut out = Canvas::new(page, Color(0xFF));
        for Seen { alpha, what } in self.morph.at(k) {
            let layer = |items: &[Item], map: Affine| {
                let layer = ed_render::Layer {
                    alpha,
                    items: items.to_vec(),
                    ..Default::default()
                };
                self.canvas(&[Item::Layer(layer)], &map, page)
            };
            let top = match what {
                What::Still { still, by, to } => {
                    let map = Affine([by * s, 0.0, 0.0, by * s, to.x * s, to.y * s]);
                    layer(&self.morph.stills()[still].items, map)
                }
                What::Items(items) => layer(&items, Affine([s, 0.0, 0.0, s, 0.0, 0.0])),
                What::Mix { of, from, to, k } => {
                    let one = |n: usize| {
                        let (f, items) = (from[n], &self.morph.stills()[of[n]].items);
                        let (x, y) = (to.w / f.w * s, to.h / f.h * s);
                        layer(
                            items,
                            Affine([x, 0.0, 0.0, y, to.x * s - f.x * x, to.y * s - f.y * y]),
                        )
                    };
                    mixed(&one(0), &one(1), k)
                }
            };
            out.paint(&top);
        }
        out
    }
}

fn dot(c: &Canvas, x: usize, y: usize) -> [i32; 3] {
    let p = c.pixels[y * c.area.width + x];
    [p[0], p[1], p[2]].map(i32::from)
}

fn like(a: [i32; 3], b: [i32; 3], by: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// Pictures of 960 by 540 pixels, one for each point.
#[test]
fn the_filmed_slides_look_as_in_powerpoint() {
    let folder = std::env::var_os("NEXIS_TEMPLATES").map(std::path::PathBuf::from);
    for n in 0..10 {
        let player = player(n, 0.75);
        for (i, k) in [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
            let c = player.picture(k);
            assert_eq!((c.area.width, c.area.height), (960, 540));
            if let Some(folder) = &folder {
                let folder = folder.join("morph");
                std::fs::create_dir_all(&folder).unwrap();
                let dots = c.straight();
                let file = png(960, 540, dots.as_flattened(), true);
                std::fs::write(folder.join(format!("{n}-{i}.png")), file).unwrap();
            }
        }
    }
    // The oval of the first case is gone after a third of the way, before
    // the triangle begins.
    let first = player(0, 0.75);
    let back = dot(&first.picture(0.0), 940, 520);
    let (oval, none) = (first.picture(0.0), first.picture(0.35));
    assert!(!like(dot(&oval, 120, 410), back, 20));
    assert!(like(dot(&none, 120, 410), back, 2));
    // A background half way is between both.
    let other = player(7, 0.75);
    let at = |k| dot(&other.picture(k), 940, 520);
    let (a, b, m) = (at(0.0), at(1.0), at(0.5));
    let p = ed_slides::morph::way(0.5);
    let mix = |i: usize| (a[i] as f32 + (b[i] - a[i]) as f32 * p).round() as i32;
    assert!(like(m, [mix(0), mix(1), mix(2)], 2));
}

/// What the processor does for a frame on a full screen; the graphics card
/// only puts the pictures in place.
#[test]
fn frames_of_the_filmed_slides_are_quick() {
    let mut text = String::new();
    for n in 0..10 {
        let start = Instant::now();
        let mut player = player(n, 1.5);
        let ready = start.elapsed();
        let mut times: Vec<_> = (0..60)
            .map(|i| {
                let start = Instant::now();
                for seen in player.morph.at(i as f32 / 59.0) {
                    std::hint::black_box(player.paint(seen.what).is_some());
                }
                player.passing.clear();
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        text += &format!(
            "case {}: opened and ready after {ready:?}, a frame {:?}, longest {:?}\n",
            n + 1,
            times[30],
            times[59]
        );
    }
    println!("{text}");
    if let Some(folder) = std::env::var_os("NEXIS_TEMPLATES") {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            std::path::Path::new(&folder).join("morph-frames.txt"),
            &text,
        )
        .unwrap();
    }
}

#[test]
fn a_picture_is_never_shown_larger_than_it_was_drawn() {
    for by in [0.1, 0.5, 0.99, 1.0, 1.2, 1.5, 2.0, 4.0] {
        let drawn = STEP.powi(level(by));
        assert!(drawn >= by * 0.98 && drawn < by * STEP * 1.02, "{by}");
    }
}

#[test]
fn two_pictures_become_one() {
    let area = Area {
        left: 0,
        top: 0,
        width: 2,
        height: 1,
    };
    let mut a = Canvas::new(area, CLEAR);
    let mut b = Canvas::new(area, CLEAR);
    a.pixels = vec![[0, 0, 0, 255], [0, 0, 0, 0]];
    b.pixels = vec![[255, 255, 255, 255], [200, 0, 0, 200]];
    assert_eq!(
        mixed(&a, &b, 0.5).pixels,
        [[128, 128, 128, 255], [100, 0, 0, 100]]
    );
    assert_eq!(mixed(&a, &b, 1.0).pixels, b.pixels);
}
