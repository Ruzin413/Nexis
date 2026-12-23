//! Against what videos of PowerPoint show. Places are in points on a slide
//! of 960 by 540, as they were set there.

use std::time::Instant;

use ed_model::doc::{CharFormat, Color as ModelColor, Emu, RichText};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;
use ed_text::{FakeShaper, TextShaper};
use proptest::prelude::*;

use super::*;

const POINT: f64 = 12_700.0;
const PX: f32 = 96.0 / 72.0;

fn place(x: f64, y: f64, w: f64, h: f64) -> Transform {
    let [x, y, w, h] = [x, y, w, h].map(|v| (v * POINT) as Emu);
    Transform::new(x, y, w, h)
}

fn shape(kind: &str, at: [f64; 4], rgb: Option<u32>) -> Shape {
    let t = place(at[0], at[1], at[2], at[3]);
    let mut s = Shape::geometry(ShapeId(0), t, Geometry::from_preset(kind));
    s.fill = Some(match rgb {
        Some(c) => Fill::Solid(ModelColor::Rgb(c)),
        None => Fill::None,
    });
    s
}

fn text(at: [f64; 4], words: &str, points: u32, rgb: u32) -> Shape {
    let mut s = shape("rect", at, None);
    let format = CharFormat {
        size: Some(points * 2),
        color: Some(ModelColor::Rgb(rgb)),
        ..CharFormat::default()
    };
    if let ShapeKind::Auto(a) = &mut s.kind {
        let mut p = SlidePara::new("");
        p.text = RichText::plain(words, format);
        a.text = Some(TextBody {
            paragraphs: vec![p],
            ..TextBody::default()
        });
    }
    s
}

/// Two slides with these shapes.
fn deck(old: Vec<Shape>, new: Vec<Shape>) -> Presentation {
    let (mut p, _) = ed_pptx::blank().unwrap();
    let layout = *p.layouts.keys().next().unwrap();
    let op = p.add_slide(layout, 1).unwrap();
    p.apply(&op).unwrap();
    for (n, shapes) in [old, new].into_iter().enumerate() {
        let slide = p.slide_ids()[n];
        for mut shape in shapes {
            shape.id = p.new_shape_id();
            let index = p.slide(slide).unwrap().shapes.len();
            let shape = Box::new(shape);
            // One that no slide can take is left out.
            let op = SlideOp::InsertShape {
                slide,
                index,
                shape,
            };
            p.apply(&op).ok();
        }
    }
    p
}

fn morph_with<S: Shaper>(shaper: S, p: &Presentation, by: By) -> Option<Morph> {
    let ids = p.slide_ids();
    let mut r = Renderer::new(shaper);
    Morph::new(&mut r, p, (ids[0], &all_there), (ids[1], &all_there), by)
}

fn morph(old: Vec<Shape>, new: Vec<Shape>, by: By) -> Morph {
    morph_with(FakeShaper, &deck(old, new), by).unwrap()
}

/// The boxes and colors of the plain outlines at a moment, in points.
fn filled(m: &Morph, k: f32) -> Vec<([i32; 4], u32)> {
    let mut all = Vec::new();
    for seen in m.at(k) {
        let items = match seen.what {
            What::Items(items) => items,
            What::Still { still, by, to } => {
                let map = Affine([by.0, 0.0, 0.0, by.1, to.x, to.y]);
                let items = m.stills[still].items.iter();
                items.map(|i| blend::mapped(i, &map)).collect()
            }
            What::Mix { .. } => continue,
        };
        for i in items {
            let (Item::Path {
                color,
                stroke: None,
                ..
            }
            | Item::Rect { color, .. }) = &i
            else {
                continue;
            };
            let b = i.bounds().unwrap();
            let b = [b.x, b.y, b.w, b.h].map(|v| (v / PX).round() as i32);
            let alpha = ((color.0 & 255) as f32 * seen.alpha).round() as u32;
            all.push((b, color.0 & !255 | alpha));
        }
    }
    // Without the slide itself.
    all.remove(0);
    all
}

const RED: Option<u32> = Some(0xFF0000);
const BLUE: Option<u32> = Some(0x0000FF);
const GREEN: Option<u32> = Some(0x00FF00);

#[test]
fn the_way_is_that_of_powerpoint() {
    // Of a box that went 800 points in 120 pictures.
    let seen = [
        (6, 0.021),
        (12, 0.078),
        (16, 0.129),
        (28, 0.309),
        (42, 0.523),
        (54, 0.679),
        (66, 0.8),
        (82, 0.911),
        (102, 0.981),
        (112, 0.996),
    ];
    for (picture, part) in seen {
        let way = way(picture as f32 / 120.0);
        assert!((way - part).abs() < 0.006, "{picture}: {way}");
    }
    assert_eq!((way(0.0), way(1.0), way(f32::NAN)), (0.0, 1.0, 1.0));
    let steps: Vec<f32> = (0..=500).map(|i| way(i as f32 / 500.0)).collect();
    assert!(steps.windows(2).all(|w| w[0] <= w[1]));
    // The black oval that goes and the triangle that comes, on 226.
    for (part, left) in [(0.102, 157.0), (0.215, 80.0), (0.278, 37.0)] {
        assert!((226.0 * leaving(part) - left).abs() < 3.0);
    }
    for (part, left) in [(0.701, 202.0), (0.8, 135.0), (0.921, 52.0)] {
        assert!((226.0 * (1.0 - coming(part)) - left).abs() < 3.5);
    }
}

#[test]
fn angles_go_the_shorter_way() {
    assert_eq!(turn(0.0, 90.0), 90.0);
    assert_eq!(turn(0.0, 270.0), -90.0);
    assert_eq!(turn(0.0, 180.0), -180.0);
    assert_eq!(turn(350.0, 20.0), 30.0);
}

#[test]
fn place_size_and_color_go_together() {
    let old = shape("rect", [60.0, 60.0, 120.0, 80.0], RED);
    let new = shape("rect", [600.0, 300.0, 240.0, 160.0], BLUE);
    let m = morph(vec![old], vec![new], By::Object);
    assert_eq!(filled(&m, 0.0), [([60, 60, 120, 80], 0xFF0000FF)]);
    assert_eq!(filled(&m, 1.0), [([600, 300, 240, 160], 0x0000FFFF)]);
    // 43.4 % of the way after 30 % of the time.
    let half = filled(&m, 0.3);
    assert_eq!(half, [([294, 164, 172, 115], 0x90006FFF)]);
}

#[test]
fn of_several_the_same_fill_counts_first_then_how_near_it_is() {
    let here = || shape("rect", [60.0, 60.0, 120.0, 120.0], RED);
    let ends = |new: Vec<Shape>| -> Vec<Option<usize>> {
        let p = deck(vec![here()], new);
        let ids = p.slide_ids().to_vec();
        let mut r = Renderer::new(FakeShaper);
        let mut of = |id| things(&mut r, &p, id, &all_there, By::Object).unwrap().1;
        let (a, b) = (of(ids[0]), of(ids[1]));
        pairs(&a, &b)
    };
    let near = |rgb| shape("rect", [200.0, 60.0, 120.0, 120.0], rgb);
    let far = |rgb| shape("rect", [700.0, 300.0, 120.0, 120.0], rgb);
    assert_eq!(ends(vec![far(RED), near(RED)]), [Some(1)]);
    assert_eq!(ends(vec![near(BLUE), far(RED)]), [Some(1)]);
    assert_eq!(ends(vec![far(GREEN), near(BLUE)]), [Some(1)]);
    // Near and large before far and of the same size.
    let large = shape("rect", [60.0, 200.0, 300.0, 240.0], GREEN);
    assert_eq!(ends(vec![far(BLUE), large]), [Some(1)]);
    // Another kind or other words are no partner, but for the name.
    let oval = || shape("ellipse", [60.0, 60.0, 120.0, 120.0], RED);
    assert_eq!(ends(vec![oval()]), [None]);
    let mut words = text([60.0, 60.0, 120.0, 120.0], "One", 18, 0);
    words.fill = here().fill;
    assert_eq!(ends(vec![words]), [None]);
    let (mut a, mut b) = (here(), oval());
    a.name = "!!x".into();
    b.name = "!!x".into();
    let m = morph(vec![a], vec![b], By::Object);
    assert!(matches!(&m.acts[..], [Act::Body(_)]));
}

#[test]
fn boxes_that_change_places_do_not_mix() {
    // Without fill, and filled: the filled one stays the filled one.
    let at = |x, y, rgb| shape("rect", [x, y, 200.0, 120.0], rgb);
    let old = vec![at(60.0, 200.0, None), at(60.0, 360.0, RED)];
    let new = vec![at(600.0, 200.0, RED), at(600.0, 360.0, None)];
    let p = deck(old, new);
    let ids = p.slide_ids().to_vec();
    let mut r = Renderer::new(FakeShaper);
    let mut of = |id| things(&mut r, &p, id, &all_there, By::Object).unwrap().1;
    // A box with neither fill, line nor text cannot be seen.
    let (a, b) = (of(ids[0]), of(ids[1]));
    assert_eq!((a.len(), b.len()), (1, 1));
    assert_eq!(pairs(&a, &b), [Some(0)]);
}

#[test]
fn lines_are_pairs_only_in_the_same_style() {
    let line = |x: f64, width: i64| {
        let mut s = shape("line", [x, 60.0, 240.0, 0.0], None);
        s.outline = Some(Outline {
            width: Some((width as f64 * POINT) as Emu),
            fill: Some(Fill::Solid(ModelColor::Rgb(0))),
            ..Outline::default()
        });
        s
    };
    let same = morph(vec![line(60.0, 3)], vec![line(400.0, 3)], By::Object);
    assert!(matches!(&same.acts[..], [Act::Moved(..)]));
    let other = morph(vec![line(60.0, 3)], vec![line(400.0, 14)], By::Object);
    assert!(matches!(&other.acts[..], [Act::Gone(_), Act::Come(_)]));
}

#[test]
fn a_mirrored_arrow_turns_over_in_space() {
    // The tail and the tip of an arrow 400 by 160 at (100, 60), when it was
    // turned by 15.6 and by 45.7 degrees.
    let arrow = |flip: bool| {
        let mut s = shape("rightArrow", [100.0, 60.0, 400.0, 160.0], RED);
        s.transform.as_mut().unwrap().flip_h = flip;
        s
    };
    let m = morph(vec![arrow(false)], vec![arrow(true)], By::Object);
    let Act::Body(body) = &m.acts[0] else {
        panic!("no pair")
    };
    let frame = body.places[0].frame;
    let seen = [
        (15.6, [(128.0, 110.0), (495.0, 132.0)]),
        (45.7, [(207.0, 125.0), (434.0, 113.0)]),
    ];
    for (degrees, points) in seen {
        let to = m.space(body, frame, 0.0, degrees / 180.0);
        for ((x, y), (u, v)) in [(100.0, 100.0), (500.0, 140.0)].into_iter().zip(points) {
            let at = to(Point::new(x * PX, y * PX));
            let (x, y) = (at.x / PX, at.y / PX);
            assert!((x - u).abs() < 4.0 && (y - v).abs() < 2.0, "{x} {y}");
        }
    }
}

#[test]
fn what_is_above_changes_half_way() {
    let red = || shape("rect", [60.0, 60.0, 200.0, 200.0], RED);
    let blue = || shape("rect", [160.0, 160.0, 200.0, 200.0], BLUE);
    let m = morph(vec![red(), blue()], vec![blue(), red()], By::Object);
    let top = |k| filled(&m, k).last().unwrap().1;
    // The change was in the picture after a third of the time.
    assert_eq!((top(0.3), top(0.36)), (0x0000FFFF, 0xFF0000FF));
}

#[test]
fn what_has_no_partner_fades_in_its_place() {
    let old = shape("ellipse", [60.0, 350.0, 120.0, 120.0], GREEN);
    let new = shape("triangle", [60.0, 350.0, 120.0, 120.0], RED);
    let m = morph(vec![old], vec![new], By::Object);
    assert_eq!(filled(&m, 0.0), [([60, 350, 120, 120], 0x00FF00FF)]);
    // Nothing of either in between.
    assert_eq!(filled(&m, 0.35), []);
    assert_eq!(filled(&m, 1.0), [([60, 350, 120, 120], 0xFF0000FF)]);
}

fn words_of(m: &Morph) -> (usize, usize, usize) {
    let count = |f: fn(&Act) -> bool| m.acts.iter().filter(|a| f(a)).count();
    (
        count(|a| matches!(a, Act::Word(_))),
        count(|a| matches!(a, Act::Gone(_))),
        count(|a| matches!(a, Act::Come(_))),
    )
}

#[test]
fn words_and_letters_find_each_other() {
    let long = "The quick brown fox jumps over the lazy dog";
    let old = || text([60.0, 60.0, 800.0, 40.0], long, 24, 0xFF0000);
    let new = |s: &str| text([400.0, 250.0, 400.0, 200.0], s, 48, 0x0000FF);
    // All nine words go to their new lines.
    let m = morph(vec![old()], vec![new(long)], By::Object);
    assert_eq!(words_of(&m), (9, 0, 0));
    // "brown" and the small "the" go, "one" comes.
    let other = "The lazy dog jumps over one quick fox";
    let m = morph(vec![old()], vec![new(other)], By::Word);
    assert_eq!(words_of(&m), (7, 2, 1));
    // Without words on their own all of it fades.
    let m = morph(vec![old()], vec![new(other)], By::Object);
    assert_eq!(words_of(&m), (0, 1, 1));
    let m = morph(vec![new("listen")], vec![new("silent")], By::Character);
    assert_eq!(words_of(&m), (6, 0, 0));
    // Words also change the box.
    let a = vec![new("alpha beta"), old()];
    let b = vec![
        new("gamma beta"),
        text([0.0, 0.0, 300.0, 40.0], "alpha", 20, 0),
    ];
    assert_eq!(words_of(&morph(a, b, By::Word)), (2, 9, 1));
}

#[test]
fn letters_are_large_enough_at_both_ends() {
    let shaper = || TextShaper::bundled().unwrap();
    let words = ["Same words", "नमस्ते दुनिया"];
    for words in words {
        let old = text([60.0, 60.0, 400.0, 60.0], words, 24, 0xFF0000);
        let new = text([400.0, 250.0, 500.0, 90.0], words, 48, 0x0000FF);
        let p = deck(vec![old], vec![new]);
        for by in [By::Object, By::Word, By::Character] {
            let m = morph_with(shaper(), &p, by).unwrap();
            // As the slides are drawn without Morph.
            for (n, k) in [(0, 0.0), (1, 1.0)] {
                let mut r = Renderer::new(shaper());
                let scene = r.scene(&p, p.slide_ids()[n]).unwrap();
                let first = scene.parts[0].1.start;
                let plain = blend::bounds(&outlined(&shaper(), &scene.items[first..]));
                let plain = plain.unwrap();
                let all: Vec<Item> = m.at(k)[1..]
                    .iter()
                    .flat_map(|s| match &s.what {
                        What::Still { still, by, to } => {
                            let to = Affine([by.0, 0.0, 0.0, by.1, to.x, to.y]);
                            let own = m.stills[*still].items.iter();
                            own.map(|i| blend::mapped(i, &to)).collect()
                        }
                        What::Items(items) => items.clone(),
                        What::Mix { .. } => panic!("not here"),
                    })
                    .collect();
                let now = blend::bounds(&all).unwrap();
                for (a, b) in [
                    (now.x, plain.x),
                    (now.y, plain.y),
                    (now.w, plain.w),
                    (now.h, plain.h),
                ] {
                    assert!((a - b).abs() < 0.1, "{words} {by:?} {k}: {now:?} {plain:?}");
                }
            }
        }
    }
}

#[test]
fn a_box_becomes_an_oval_point_by_point() {
    let r = Rect::new(0.0, 0.0, 100.0, 100.0);
    let oval = crate::geom::ellipse(r);
    let [a, b] = matched(&crate::geom::rect(r), &oval);
    assert!(path::same_steps(&a, &b));
    // Both ends are what they were.
    for (cmds, area) in [(&a, 10_000.0), (&b, 7_854.0)] {
        let points: Vec<Point> = cmds
            .iter()
            .filter_map(|c| match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        let cross = |w: &[Point]| w[0].x * w[1].y - w[1].x * w[0].y;
        let own = points.windows(2).map(cross).sum::<f32>().abs() / 2.0;
        assert!((own - area).abs() < 25.0, "{own}");
    }
}

#[test]
fn the_shadow_changes_with_the_form() {
    let one = |kind: &str| {
        let mut s = shape(kind, [100.0, 100.0, 200.0, 200.0], RED);
        s.name = "!!x".into();
        s.shadow = Some(ShadowSetting::On(Shadow {
            blur: 0,
            distance: (10.0 * POINT) as _,
            direction: 0,
            alpha: 50_000,
            color: ModelColor::Rgb(0),
        }));
        s
    };
    let m = morph(vec![one("rect")], vec![one("ellipse")], By::Object);
    // The shadow first, 10 points to the right, then the shape.
    let end = filled(&m, 1.0);
    assert_eq!(end[0].0, [110, 100, 200, 200]);
    assert_eq!(end[1], ([100, 100, 200, 200], 0xFF0000FF));
    let shows = m.at(1.0);
    let Some(What::Items(items)) = shows.last().map(|s| &s.what) else {
        panic!("no outlines")
    };
    // Of the oval, not of the box: no point near the corner.
    let Item::Path { cmds, .. } = &items[0] else {
        panic!("no shadow")
    };
    for c in cmds {
        c.map(|p| {
            let (x, y) = (p.x / PX - 210.0, p.y / PX - 200.0);
            assert!(x.hypot(y) < 101.0, "{x} {y}");
            p
        });
    }
}

#[test]
fn gradients_that_only_grow_are_stretched_pictures() {
    let bytes = include_bytes!("../../tests/data/morph.pptx");
    let (p, _) = ed_pptx::open(bytes).unwrap();
    let mut r = Renderer::new(FakeShaper);
    let mut flat = |n: usize| -> Vec<bool> {
        let ids = [p.slide_ids()[2 * n], p.slide_ids()[2 * n + 1]];
        let (old, new) = (
            (ids[0], &all_there as &There),
            (ids[1], &all_there as &There),
        );
        let m = Morph::new(&mut r, &p, old, new, By::Object).unwrap();
        // It fills its box on both slides and half way.
        let bodies = m.acts.iter().filter_map(|a| match a {
            Act::Body(b) => Some(b),
            _ => None,
        });
        let mut all = Vec::new();
        for b in bodies {
            let Look::Form(parts, _) = &b.look else {
                continue;
            };
            all.push(parts[0].flat.is_some());
            if let Some(pair) = parts[0].flat {
                for (still, place) in pair.iter().zip(&b.places) {
                    let (own, f) = (m.stills[*still].bounds, place.frame);
                    assert!((own.x - f.x).abs() < 0.1 && (own.w - f.w).abs() < 0.1);
                }
            }
        }
        all
    };
    // The box and the text without a fill; the box with two gradients.
    assert_eq!(flat(6), [true, false]);
    assert_eq!(flat(7), [true]);
    // One that turns, and corners that change.
    assert_eq!(flat(0), [false]);
    assert_eq!(flat(5), [false, false, false]);
}

#[test]
fn too_much_on_a_slide_fades() {
    let one = |i: usize| shape("rect", [i as f64, 0.0, 10.0, 10.0], RED);
    let many = |n: usize| (0..n).map(one).collect::<Vec<_>>();
    let try_it = |n| morph_with(FakeShaper, &deck(many(n), many(1)), By::Object);
    assert!(try_it(MOST_SHAPES).is_some());
    assert!(try_it(MOST_SHAPES + 1).is_none());
    // Nothing on them at all.
    let empty = morph(Vec::new(), Vec::new(), By::Word);
    assert_eq!(empty.at(0.5).len(), 1);
}

/// The ten cases that were filmed in PowerPoint.
#[test]
fn the_filmed_slides_find_their_pairs() {
    let bytes = include_bytes!("../../tests/data/morph.pptx");
    let (p, _) = ed_pptx::open(bytes).unwrap();
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let kinds: Vec<String> = (0..10)
        .map(|n| {
            let (old, new) = (p.slide_ids()[2 * n], p.slide_ids()[2 * n + 1]);
            let t = p.slide(new).unwrap().transition.clone().unwrap();
            let key = crate::transitions_list::key_of(&t.kind).unwrap();
            let by = By::of(&key).unwrap();
            let m = Morph::new(&mut r, &p, (old, &all_there), (new, &all_there), by);
            let mut kinds: Vec<&str> = Vec::new();
            for a in &m.unwrap().acts {
                kinds.push(match a {
                    Act::Gone(_) => "gone",
                    Act::Come(_) => "come",
                    Act::Moved(..) => "moved",
                    Act::Body(_) => "body",
                    Act::Mix(..) => "mix",
                    Act::Word(_) => "word",
                });
            }
            kinds.sort_unstable();
            kinds.dedup();
            kinds.join(" ")
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "body come gone",
            "body word",
            "come gone word",
            "word",
            "come gone",
            "body",
            "body word",
            "body",
            "mix",
            "word",
        ]
    );
}

fn any_shape() -> impl Strategy<Value = Shape> {
    let size = prop_oneof![
        Just(0i64),
        -5_000_000..9_000_000i64,
        Just(i64::MAX / 4),
        Just(i64::MIN / 4)
    ];
    let kind = prop::sample::select(vec![
        "rect",
        "ellipse",
        "line",
        "star5",
        "can",
        "roundRect",
        "wedgeRectCallout",
        "nothing",
    ]);
    let name = prop::sample::select(vec!["", "!!", "!!a", "Box"]);
    let words = prop::sample::select(vec!["", " ", "a b a", "नमस्ते\u{b}a"]);
    let turn = (any::<i32>(), any::<bool>(), any::<bool>());
    (
        kind,
        name,
        words,
        [&size, &size, &size, &size].map(|s| s.clone()),
        turn,
    )
        .prop_map(
            |(kind, name, words, [x, y, w, h], (rotation, flip_h, flip_v))| {
                let mut s = text([0.0; 4], words, 18, 0);
                if let ShapeKind::Auto(a) = &mut s.kind {
                    a.geometry = Geometry::from_preset(kind);
                }
                s.name = name.into();
                s.fill = Some(Fill::Solid(ModelColor::Rgb(rotation as u32 & 0xFF)));
                s.transform = Some(Transform {
                    rotation,
                    flip_h,
                    flip_v,
                    ..Transform::new(x, y, w, h)
                });
                s
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn strange_shapes_do_no_harm(
        old in prop::collection::vec(any_shape(), 0..6),
        new in prop::collection::vec(any_shape(), 0..6),
        by in prop::sample::select(vec![By::Object, By::Word, By::Character]),
    ) {
        if let Some(m) = morph_with(FakeShaper, &deck(old, new), by) {
            for k in [-1.0, 0.0, 0.2, 0.34, 0.5, 0.9, 1.0, f32::INFINITY] {
                for seen in m.at(k) {
                    prop_assert!((0.0..=1.0).contains(&seen.alpha));
                    if let What::Still { still, .. } = seen.what {
                        let b = m.stills()[still].bounds;
                        prop_assert!(b.w > 0.0 && b.h > 0.0);
                    }
                }
            }
        }
    }
}

/// 100 shapes with words that all move, grow and change their color.
fn hundred() -> Presentation {
    let all = |far: f64, large: f64, rgb: u32| {
        let kinds = ["rect", "ellipse", "roundRect", "star5"];
        let one = |i: usize| {
            let (x, y) = ((i % 10) as f64 * 90.0, (i / 10) as f64 * 50.0);
            let at = [x + far, y + far / 2.0, 60.0 * large, 36.0 * large];
            let mut s = text(at, &format!("Shape {i} here"), 10, 0xFFFFFF ^ rgb);
            if let ShapeKind::Auto(a) = &mut s.kind {
                a.geometry = Geometry::from_preset(kinds[i % 4]);
            }
            s.fill = Some(Fill::Solid(ModelColor::Rgb(rgb)));
            s
        };
        (0..100).map(one).collect::<Vec<_>>()
    };
    deck(all(0.0, 1.0, 0x4472C4), all(40.0, 1.4, 0xED7D31))
}

/// A frame has 16 ms for everything. The numbers go to a file for whoever
/// looks after them.
#[test]
fn a_hundred_shapes_take_little_of_a_frame() {
    let p = hundred();
    let start = Instant::now();
    let m = morph_with(TextShaper::bundled().unwrap(), &p, By::Object).unwrap();
    let ready = start.elapsed();
    let mut times: Vec<_> = (0..120)
        .map(|i| {
            let start = Instant::now();
            std::hint::black_box(m.at(i as f32 / 119.0));
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let text = format!(
        "100 shapes, 300 words: ready after {ready:?}, a frame {:?}, longest {:?}, debug {}\n",
        times[60],
        times[119],
        cfg!(debug_assertions)
    );
    println!("{text}");
    if let Some(folder) = std::env::var_os("NEXIS_TEMPLATES") {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            std::path::Path::new(&folder).join("morph-engine.txt"),
            &text,
        )
        .unwrap();
    }
    assert!(times[60].as_millis() < 40, "{text}");
}
