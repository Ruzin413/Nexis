mod common;

use common::bounds;
use ed_render::{PathCmd, Point};
use ed_shapes::{Dash, EndKind, EndSize, LineEnd, dashes, with_ends};
use proptest::prelude::*;

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn end(kind: EndKind, width: EndSize, length: EndSize) -> LineEnd {
    LineEnd {
        kind,
        width,
        length,
    }
}

const LINE: [PathCmd; 2] = [
    PathCmd::MoveTo(Point { x: 0.0, y: 0.0 }),
    PathCmd::LineTo(Point { x: 200.0, y: 0.0 }),
];

/// Sizes measured in pictures that PowerPoint made: how far a head goes back
/// from the end of the line and past it, and how wide it is.
#[test]
fn heads_have_the_size_of_office() {
    use EndKind::*;
    use EndSize::*;
    let all = [
        (8.0, Triangle, Small, Small, 16.0, 0.0, 16.0),
        (8.0, Triangle, Medium, Medium, 24.0, 0.0, 24.0),
        (8.0, Triangle, Small, Large, 40.0, 0.0, 16.0),
        (1.0, Triangle, Large, Small, 5.33, 0.0, 13.33),
        (8.0, Stealth, Large, Large, 40.0, 0.0, 40.0),
        (16.0, Diamond, Medium, Medium, 24.0, 24.0, 48.0),
        (4.0, Oval, Small, Large, 10.0, 10.0, 8.0),
        (8.0, Open, Small, Small, 27.4, 0.0, 28.0),
        (8.0, Open, Medium, Medium, 36.0, 0.0, 36.0),
        (8.0, Open, Large, Large, 48.2, 0.0, 48.0),
        (4.0, Open, Large, Small, 12.6, 0.0, 24.0),
        (1.0, Open, Small, Small, 6.7, 0.0, 7.7),
    ];
    for (width, kind, w, l, back, past, wide) in all {
        let made = with_ends(&LINE, width, LineEnd::default(), end(kind, w, l));
        let b = bounds(&made.heads[0]).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 0.45;
        assert!(near(200.0 - b.x, back), "{kind:?} {w:?} {l:?}: {b:?}");
        assert!(near(b.x + b.w - 200.0, past), "{kind:?} {w:?} {l:?}: {b:?}");
        assert!(near(b.h, wide), "{kind:?} {w:?} {l:?}: {b:?}");
        // The line stops behind the tip and still touches the head.
        let PathCmd::LineTo(stop) = made.line[1] else {
            panic!()
        };
        assert!(stop.x < 200.0 && stop.x > b.x, "{kind:?}: {stop:?}");
    }
}

#[test]
fn a_head_at_the_start_points_the_other_way() {
    let made = with_ends(
        &LINE,
        4.0,
        end(EndKind::Triangle, EndSize::Medium, EndSize::Medium),
        LineEnd::default(),
    );
    let b = bounds(&made.heads[0]).unwrap();
    assert_eq!((b.x.round(), (b.x + b.w).round()), (0.0, 12.0));
    assert!(matches!(made.line[0], PathCmd::MoveTo(q) if q.x > 1.0));
    assert_eq!(made.line[1], PathCmd::LineTo(p(200.0, 0.0)));
}

#[test]
fn closed_shapes_have_no_heads() {
    let mut path = LINE.to_vec();
    path.extend([PathCmd::LineTo(p(0.0, 50.0)), PathCmd::Close]);
    let arrow = end(EndKind::Triangle, EndSize::Medium, EndSize::Medium);
    assert!(with_ends(&path, 1.0, arrow, arrow).heads.is_empty());
}

fn pieces(path: &[PathCmd]) -> Vec<(f32, f32)> {
    let round = |x: f32| (x * 1000.0).round() / 1000.0;
    let mut out: Vec<(f32, f32)> = Vec::new();
    for c in path {
        match c {
            PathCmd::MoveTo(p) => out.push((round(p.x), round(p.x))),
            PathCmd::LineTo(p) => out.last_mut().unwrap().1 = round(p.x),
            _ => panic!(),
        }
    }
    out
}

#[test]
fn dashes_are_those_of_office() {
    // A line of 10 pixels that PowerPoint drew: dashes of 40, gaps of 30, dots
    // of 10. The last dash ends with the line.
    let made = dashes(&LINE, Dash::DashDot.pattern(), 10.0, false);
    assert_eq!(
        pieces(&made),
        [(0., 40.), (70., 80.), (110., 150.), (180., 190.)]
    );
    // With round ends the dash is as long, ends included.
    let made = dashes(&LINE, Dash::Dash.pattern(), 10.0, true);
    assert_eq!(pieces(&made), [(0., 30.), (70., 100.), (140., 170.)]);
    assert_eq!(dashes(&LINE, Dash::Solid.pattern(), 1.0, false), LINE);
}

#[test]
fn a_closed_line_shows_no_seam() {
    let square = [
        PathCmd::MoveTo(p(0.0, 0.0)),
        PathCmd::LineTo(p(100.0, 0.0)),
        PathCmd::LineTo(p(100.0, 100.0)),
        PathCmd::LineTo(p(0.0, 100.0)),
        PathCmd::Close,
    ];
    // 400 around, 28 a pattern: 14 times.
    let made = dashes(&square, Dash::Dash.pattern(), 4.0, false);
    let starts: Vec<usize> = made
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, PathCmd::MoveTo(_)))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(starts.len(), 14);
    // One dash bends around the corner where the square begins.
    let last = &made[*starts.last().unwrap()..];
    assert_eq!(last.len(), 3);
    assert_eq!(last[1], PathCmd::LineTo(p(0.0, 0.0)));
}

#[test]
fn names_come_back() {
    for d in Dash::ALL {
        assert_eq!(Dash::from_name(d.name()), d);
    }
    for k in EndKind::ALL {
        assert_eq!(EndKind::from_name(k.name()), k);
    }
    for s in EndSize::ALL {
        assert_eq!(EndSize::from_name(s.name()), s);
    }
}

fn any_path() -> impl Strategy<Value = Vec<PathCmd>> {
    let point = || {
        prop_oneof![
            4 => (-50f32..500.0, -50f32..500.0).prop_map(|(x, y)| p(x, y)),
            1 => any::<(f32, f32)>().prop_map(|(x, y)| p(x, y)),
        ]
    };
    let cmd = prop_oneof![
        point().prop_map(PathCmd::MoveTo),
        point().prop_map(PathCmd::LineTo),
        (point(), point()).prop_map(|(a, b)| PathCmd::QuadTo(a, b)),
        (point(), point(), point()).prop_map(|(a, b, c)| PathCmd::CubicTo(a, b, c)),
        Just(PathCmd::Close),
    ];
    prop::collection::vec(cmd, 0..8)
}

proptest! {
    #[test]
    fn any_line_can_be_drawn(
        path in any_path(),
        width in prop_oneof![0f32..30.0, any::<f32>()],
        kinds in (0..6usize, 0..6usize),
        dash in prop::collection::vec(prop_oneof![-1f32..9.0, any::<f32>()], 0..5),
        round in any::<bool>(),
    ) {
        let of = |k: usize| end(EndKind::ALL[k], EndSize::Small, EndSize::Large);
        let made = with_ends(&path, width, of(kinds.0), of(kinds.1));
        prop_assert!(made.heads.len() <= 2 * path.len());
        let made = dashes(&path, &dash, width, round);
        prop_assert!(made.len() < 500_000);
    }
}
