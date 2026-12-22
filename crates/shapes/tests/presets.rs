mod common;

use common::bounds;
use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{Adjust, Custom, CustomCmd, CustomHandle, CustomPath, Fill, HandleRange, Value};
use ed_shapes::{gallery, preset, preset_names};
use proptest::prelude::*;

const FRAME: Rect = Rect {
    x: 10.0,
    y: 20.0,
    w: 200.0,
    h: 100.0,
};

fn near(a: Point, x: f32, y: f32) -> bool {
    (a.x - x).abs() < 0.02 && (a.y - y).abs() < 0.02
}

fn adjust(values: &[(&str, i64)]) -> Vec<Adjust> {
    values.iter().map(|(n, v)| (n.to_string(), *v)).collect()
}

/// The corners of a shape of straight lines.
fn corners(name: &str, adjusts: &[Adjust]) -> Vec<(f32, f32)> {
    let all = preset(name).unwrap().outlines(FRAME, adjusts);
    all[0]
        .cmds
        .iter()
        .filter_map(|c| match c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some((p.x.round(), p.y.round())),
            _ => None,
        })
        .collect()
}

#[test]
fn known_shapes_have_their_corners() {
    let rect = [(10., 20.), (210., 20.), (210., 120.), (10., 120.)];
    assert_eq!(corners("rect", &[]), rect);
    assert_eq!(
        corners("triangle", &[]),
        [(10., 120.), (110., 20.), (210., 120.)]
    );
    let leaning = [(10., 120.), (10., 20.), (210., 120.)];
    assert_eq!(corners("triangle", &adjust(&[("adj", 0)])), leaning);
    // The head of the arrow is half as long as the shape is high, its shaft
    // half as high.
    let arrow = [
        (10., 45.),
        (160., 45.),
        (160., 20.),
        (210., 70.),
        (160., 120.),
        (160., 95.),
        (10., 95.),
    ];
    assert_eq!(corners("rightArrow", &[]), arrow);
    assert!(preset("rectangle").is_none());
}

#[test]
fn an_oval_is_an_oval() {
    let oval = &preset("ellipse").unwrap().outlines(FRAME, &[])[0];
    let mut at = Point::default();
    for c in &oval.cmds {
        match *c {
            PathCmd::MoveTo(p) => at = p,
            PathCmd::CubicTo(a, b, p) => {
                for i in 0..=10 {
                    let t = i as f32 / 10.0;
                    let u = 1.0 - t;
                    let mix = |s: f32, a: f32, b: f32, e: f32| {
                        u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * e
                    };
                    let x = (mix(at.x, a.x, b.x, p.x) - 110.0) / 100.0;
                    let y = (mix(at.y, a.y, b.y, p.y) - 70.0) / 50.0;
                    assert!((x.hypot(y) - 1.0).abs() < 0.001);
                }
                at = p;
            }
            PathCmd::Close => {}
            _ => panic!("{c:?}"),
        }
    }
    // Text goes into the box whose corners lie on the oval.
    let text = preset("ellipse").unwrap().text_area(FRAME, &[]);
    assert!((text.w - 200.0 * 0.5f32.sqrt()).abs() < 0.02);
}

#[test]
fn angles_are_those_one_sees() {
    // An arc from 45 degrees below the right side to straight down: in a wide
    // frame it starts where the line at 45 degrees cuts the oval.
    let a = adjust(&[("adj1", 2_700_000), ("adj2", 5_400_000)]);
    let arc = preset("arc").unwrap().outlines(FRAME, &a);
    let stroked = arc.iter().find(|o| o.stroke).unwrap();
    let PathCmd::MoveTo(p) = stroked.cmds[0] else {
        panic!()
    };
    assert!((p.x - 110.0 - (p.y - 70.0)).abs() < 0.05, "{p:?}");
    let Some(PathCmd::CubicTo(_, _, end)) = stroked.cmds.last() else {
        panic!()
    };
    assert!(near(*end, 110.0, 120.0), "{end:?}");
}

#[test]
fn every_preset_can_be_drawn_at_any_size() {
    assert_eq!(preset_names().len(), 187);
    let sizes = [
        (200.0, 100.0),
        (100.0, 200.0),
        (0.0, 50.0),
        (50.0, 0.0),
        (0.0, 0.0),
        (5000.0, 3.0),
    ];
    for name in preset_names() {
        let g = preset(name).unwrap();
        for (w, h) in sizes {
            let frame = Rect::new(10.0, 20.0, w, h);
            let parts = g.outlines(frame, &[]);
            assert!(!parts.is_empty(), "{name}");
            for p in &parts {
                assert!(matches!(p.cmds[0], PathCmd::MoveTo(_)), "{name}");
                let b = bounds(&p.cmds).unwrap_or_default();
                assert!([b.x, b.y, b.w, b.h].iter().all(|v| v.is_finite()), "{name}");
            }
            if w == 200.0 && !name.contains("allout") && !name.starts_with("curved") {
                for b in parts.iter().filter_map(|p| bounds(&p.cmds)) {
                    let out = (frame.x - b.x).max(b.x + b.w - frame.x - frame.w);
                    assert!(out < 1.0, "{name} is {out} too wide");
                }
            }
            let t = g.text_area(frame, &[]);
            assert!(t.w >= 0.0 && t.h >= 0.0, "{name}");
            g.sites(frame, &[]);
            for i in 0..g.handles(frame, &[]).len() {
                g.drag(i, Point::new(30.0, 40.0), frame, &[]);
            }
        }
    }
}

#[test]
fn a_handle_follows_the_mouse() {
    let round = preset("roundRect").unwrap();
    // The handle lies on the upper edge, where the corner ends.
    let at = round.handles(FRAME, &[])[0];
    assert!(near(at, 10.0 + 16.667, 20.0), "{at:?}");
    let moved = round.drag(0, Point::new(40.0, 60.0), FRAME, &[]);
    assert_eq!(moved, adjust(&[("adj", 30_000)]));
    // No corner is larger than half the shorter side.
    let moved = round.drag(0, Point::new(200.0, 60.0), FRAME, &[]);
    assert_eq!(moved, adjust(&[("adj", 50_000)]));

    // The tip of a speech bubble goes anywhere.
    let bubble = preset("wedgeRectCallout").unwrap();
    let moved = bubble.drag(0, Point::new(-90.0, 320.0), FRAME, &[]);
    assert_eq!(moved, adjust(&[("adj1", -100_000), ("adj2", 250_000)]));
    assert!(near(bubble.handles(FRAME, &moved)[0], -90.0, 320.0));

    // A pie is cut at the angle of the mouse.
    let pie = preset("pie").unwrap();
    let moved = pie.drag(0, Point::new(150.0, 110.0), FRAME, &[]);
    assert!((moved[0].1 - 2_700_000).abs() < 2_000, "{moved:?}");
}

/// Dragging a handle to where it can be reaches that place, and a handle that
/// is dropped where it is stays there.
#[test]
fn every_handle_can_be_dragged() {
    let mut bad = Vec::new();
    for name in preset_names() {
        let g = preset(name).unwrap();
        let handles = g.handles(FRAME, &[]);
        for (i, at) in handles.iter().enumerate() {
            let still = g.handles(FRAME, &g.drag(i, *at, FRAME, &[]))[i];
            if !near(still, at.x, at.y) {
                bad.push(format!("{name} {i}: {at:?} moved to {still:?}"));
            }
            for to in [Point::new(60.0, 50.0), Point::new(150.0, 90.0)] {
                let there = g.handles(FRAME, &g.drag(i, to, FRAME, &[]))[i];
                let again = g.handles(FRAME, &g.drag(i, there, FRAME, &[]))[i];
                if (again.x - there.x).hypot(again.y - there.y) > 0.6 {
                    bad.push(format!("{name} {i}: {there:?} moved to {again:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn connectors_dock_in_the_middle_of_the_sides() {
    let sites = preset("rect").unwrap().sites(FRAME, &[]);
    let found: Vec<_> = sites.iter().map(|s| (s.at.x, s.at.y, s.angle)).collect();
    let sides = [
        (110., 20., 270.),
        (10., 70., 180.),
        (110., 120., 90.),
        (210., 70., 0.),
    ];
    assert_eq!(found, sides);
}

#[test]
fn a_shape_of_the_file_is_drawn() {
    let v = |s: &str| Value::from(s);
    let own = Custom {
        adjusts: vec![("a".into(), "val 25000".into())],
        guides: vec![
            ("x1".into(), "*/ w a 100000".into()),
            ("x2".into(), "+- r 0 x1".into()),
            ("odd".into(), "nonsense 1 2".into()),
        ],
        handles: vec![CustomHandle {
            polar: false,
            first: Some(HandleRange {
                adjust: "a".into(),
                min: v("0"),
                max: v("50000"),
            }),
            second: None,
            at: [v("x1"), v("t")],
        }],
        sites: vec![[v("3cd4"), v("hc"), v("t")]],
        text: Some([v("x1"), v("t"), v("x2"), v("b")]),
        paths: vec![
            CustomPath {
                cmds: vec![
                    CustomCmd::MoveTo([v("x1"), v("t")]),
                    CustomCmd::LineTo([v("x2"), v("b")]),
                    CustomCmd::Close,
                    // Goes on from where the closed part began.
                    CustomCmd::LineTo([v("l"), v("nobody")]),
                ],
                ..CustomPath::default()
            },
            CustomPath {
                w: 2.0,
                h: 4.0,
                fill: Fill::from_name("darkenLess"),
                stroke: false,
                cmds: vec![
                    CustomCmd::MoveTo([v("1"), v("1")]),
                    CustomCmd::CubicTo([v("0"), v("0"), v("2"), v("2"), v("2"), v("4")]),
                ],
            },
        ],
    };
    let g = own.geometry();
    let a = g.outlines(FRAME, &[]);
    let p = Point::new;
    let line = [
        PathCmd::MoveTo(p(60.0, 20.0)),
        PathCmd::LineTo(p(160.0, 120.0)),
        PathCmd::Close,
        PathCmd::MoveTo(p(60.0, 20.0)),
        PathCmd::LineTo(p(10.0, 20.0)),
    ];
    assert_eq!(a[0].cmds, line);
    let curve = [
        PathCmd::MoveTo(p(110.0, 45.0)),
        PathCmd::CubicTo(p(10.0, 20.0), p(210.0, 70.0), p(210.0, 120.0)),
    ];
    assert_eq!(a[1].cmds, curve);
    assert_eq!((a[1].fill, a[1].stroke), (Fill::DarkenLess, false));
    assert_eq!(g.text_area(FRAME, &[]), Rect::new(60.0, 20.0, 100.0, 100.0));
    let moved = g.drag(0, p(20.0, 0.0), FRAME, &[]);
    assert_eq!(moved, adjust(&[("a", 5_000)]));
    assert_eq!(g.sites(FRAME, &moved)[0].angle, 270.0);
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("w".to_string()),
        Just("a".to_string()),
        Just("g".to_string()),
        Just("3cd4".to_string()),
        any::<i32>().prop_map(|v| v.to_string()),
        any::<f64>().prop_map(|v| v.to_string()),
        ".{0,6}",
    ]
}

fn any_value() -> impl Strategy<Value = Value> {
    any_text().prop_map(|s| Value::from(s.as_str()))
}

fn any_formula() -> impl Strategy<Value = String> {
    let op = prop::sample::select(vec![
        "val", "*/", "+-", "+/", "?:", "abs", "at2", "cat2", "cos", "max", "min", "mod", "pin",
        "sat2", "sin", "sqrt", "tan", "what",
    ]);
    (op, prop::collection::vec(any_text(), 0..4))
        .prop_map(|(op, a)| format!("{op} {}", a.join(" ")))
}

fn any_guides() -> impl Strategy<Value = Vec<(String, String)>> {
    prop::collection::vec(
        (
            prop::sample::select(vec!["a".to_string(), "g".to_string(), "w".to_string()]),
            any_formula(),
        ),
        0..5,
    )
}

fn any_cmd() -> impl Strategy<Value = CustomCmd> {
    prop_oneof![
        Just(CustomCmd::Close),
        [any_value(), any_value()].prop_map(CustomCmd::MoveTo),
        [any_value(), any_value()].prop_map(CustomCmd::LineTo),
        [any_value(), any_value(), any_value(), any_value()].prop_map(CustomCmd::ArcTo),
        [any_value(), any_value(), any_value(), any_value()].prop_map(CustomCmd::QuadTo),
    ]
}

proptest! {
    #[test]
    fn nonsense_in_a_file_does_no_harm(
        adjusts in any_guides(),
        guides in any_guides(),
        cmds in prop::collection::vec(any_cmd(), 0..8),
        at in [any_value(), any_value()],
        ends in [any_value(), any_value()],
        size in any::<(f64, f64, f32, f32)>(),
        polar in any::<bool>(),
    ) {
        let range = HandleRange { adjust: "a".into(), min: ends[0].clone(), max: ends[1].clone() };
        let own = Custom {
            adjusts,
            guides,
            handles: vec![CustomHandle { polar, first: Some(range.clone()), second: Some(range), at: at.clone() }],
            sites: vec![[ends[0].clone(), at[0].clone(), at[1].clone()]],
            text: Some([at[0].clone(), at[1].clone(), ends[0].clone(), ends[1].clone()]),
            paths: vec![CustomPath { w: size.0, h: size.1, cmds, ..CustomPath::default() }],
        };
        let g = own.geometry();
        let frame = Rect::new(0.0, 0.0, size.2, size.3);
        g.outlines(frame, &[]);
        g.text_area(frame, &[]);
        g.sites(frame, &[]);
        g.drag(0, Point::new(1.0, 1.0), frame, &[]);
    }

    #[test]
    fn any_adjust_value_can_be_drawn(shape in 0..187usize, a in any::<[i64; 8]>(), w in 0f32..2000.0, h in 0f32..2000.0) {
        let g = preset(gallery()[shape].name).unwrap();
        let a: Vec<Adjust> = g.defaults().into_iter().zip(a).map(|((n, _), v)| (n, v)).collect();
        let frame = Rect::new(0.0, 0.0, w, h);
        for o in g.outlines(frame, &a) {
            prop_assert!(o.cmds.len() < 1000);
        }
        for i in 0..g.handles(frame, &a).len() {
            g.drag(i, Point::new(1.0, 1.0), frame, &a);
        }
    }
}
