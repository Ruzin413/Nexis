//! The ten cases that were filmed in PowerPoint, drawn here, and the time a
//! frame takes besides the graphics card.

use std::time::Instant;

use ed_slides::morph::{By, all_there};
use ed_slides::transitions_list::key_of;
use ed_slides::{Renderer, png::png};
use ed_text::TextShaper;

use super::*;

/// `k` of the way from one picture to the other.
fn mixed(a: &Canvas, b: &Canvas, k: f32) -> Canvas {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k).round() as u8;
    let mut out = Canvas::new(a.area, CLEAR);
    for ((p, a), b) in out.pixels.iter_mut().zip(&a.pixels).zip(&b.pixels) {
        *p = std::array::from_fn(|i| part(a[i], b[i]));
    }
    out
}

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
                    let map = Affine([by.0 * s, 0.0, 0.0, by.1 * s, to.x * s, to.y * s]);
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
                std::hint::black_box(player.layers(i as f32 / 59.0).len());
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
        let drawn = STEP.powi(level((by, by / 2.0)));
        assert!(drawn >= by * 0.98 && drawn < by * STEP * 1.02, "{by}");
    }
}

#[test]
fn two_pictures_become_one() {
    let area = Area {
        left: 0,
        top: 0,
        width: 4,
        height: 1,
    };
    let (black, white, none) = ([0, 0, 0, 255], [255; 4], [0; 4]);
    let (mut a, mut b) = (Canvas::new(area, CLEAR), Canvas::new(area, CLEAR));
    a.pixels = vec![black, black, none, none];
    b.pixels = vec![white, none, white, none];
    let below = Color(0x336699FF);
    let halves = |a: &Canvas, b: &Canvas| {
        let [p, q] = split(a, b);
        let whole = Canvas {
            area,
            pixels: a.pixels.clone(),
        };
        [whole, p, q]
    };
    let own = [halves(&a, &b), halves(&b, &a)];
    for k in [0.0, 0.2, 0.49, 0.5, 0.8, 1.0] {
        let mut good = Canvas::new(area, below);
        good.paint(&mixed(&a, &b, k));
        let mut out = Canvas::new(area, below);
        for (side, part, strong) in fading(k) {
            out.paint(&mixed(&Canvas::new(area, CLEAR), &own[side][part], strong));
        }
        for (x, y) in out.pixels.iter().zip(&good.pixels) {
            assert!(
                x.iter().zip(y).all(|(x, y)| x.abs_diff(*y) <= 2),
                "{k} {x:?} {y:?}"
            );
        }
    }
}

#[test]
fn parts_are_painted_together_where_the_order_does_not_show() {
    let at = |x: f32| Rect::new(x, 0.0, 10.0, 10.0);
    let names = |all: Vec<(f32, Rect, char)>| -> Vec<String> {
        runs(all)
            .into_iter()
            .map(|r| r.parts.into_iter().collect())
            .collect()
    };
    // Two shapes side by side, each a box with something faint on it.
    let apart = vec![
        (1.0, at(0.0), 'a'),
        (0.5, at(0.0), 'b'),
        (1.0, at(20.0), 'c'),
        (0.5, at(20.0), 'd'),
    ];
    assert_eq!(names(apart), ["ac", "bd"]);
    // The second one lies over the first.
    let over = vec![
        (1.0, at(0.0), 'a'),
        (0.5, at(0.0), 'b'),
        (1.0, at(5.0), 'c'),
        (0.5, at(5.0), 'd'),
    ];
    assert_eq!(names(over), ["a", "b", "c", "d"]);
    // On one of the same strength it is painted after it.
    let same = vec![
        (1.0, at(0.0), 'a'),
        (0.5, at(20.0), 'b'),
        (1.0, at(5.0), 'c'),
    ];
    assert_eq!(names(same), ["ac", "b"]);
}
