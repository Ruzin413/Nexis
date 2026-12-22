use ed_render::{PathCmd, Point, Rect, path_bounds};
use ed_shapes::{Piece, TextLine, bend, warp, warp_names};

const FRAME: Rect = Rect {
    x: 100.0,
    y: 50.0,
    w: 200.0,
    h: 80.0,
};

fn square(x: f32, y: f32, w: f32, h: f32) -> Piece {
    let p = Point::new;
    Piece {
        cmds: vec![
            PathCmd::MoveTo(p(x, y)),
            PathCmd::LineTo(p(x + w, y)),
            PathCmd::LineTo(p(x + w, y + h)),
            PathCmd::LineTo(p(x, y + h)),
            PathCmd::Close,
        ],
        x: (x, x + w),
        bends: false,
    }
}

fn line(pieces: Vec<Piece>, baseline: f32) -> TextLine {
    TextLine {
        pieces,
        baseline,
        descent: 0.0,
    }
}

#[test]
fn text_fills_the_frame() {
    let text = [line(
        vec![square(10., 5., 10., 10.), square(30., 5., 20., 10.)],
        15.,
    )];
    let made = bend(warp("textPlain").unwrap(), FRAME, &[], &text, 0.5);
    let near = |a: Rect, b: [f32; 4]| {
        let off = [a.x - b[0], a.y - b[1], a.w - b[2], a.h - b[3]];
        assert!(off.iter().all(|v| v.abs() < 0.05), "{a:?} is not {b:?}");
    };
    near(path_bounds(&made[0][0]).unwrap(), [100., 50., 50., 80.]);
    near(path_bounds(&made[0][1]).unwrap(), [200., 50., 100., 80.]);
}

#[test]
fn letters_stand_on_a_bow() {
    // Half an oval of 200 by 80; the middle letter stands on its top.
    let letters = (0..3)
        .map(|i| square(i as f32 * 12., 0., 10., 10.))
        .collect();
    let made = bend(
        warp("textArchUp").unwrap(),
        FRAME,
        &[],
        &[line(letters, 10.)],
        0.5,
    );
    let middle = path_bounds(&made[0][1]).unwrap();
    assert!((middle.x - 195.0).abs() < 0.2, "{middle:?}");
    assert!((middle.y - 40.0).abs() < 0.2, "{middle:?}");
    // Letters keep their size and form.
    assert!((middle.w - 10.0).abs() < 0.2 && made[0][0].len() == 5);
    let (first, last) = (
        path_bounds(&made[0][0]).unwrap(),
        path_bounds(&made[0][2]).unwrap(),
    );
    assert!(first.y > middle.y && (first.y - last.y).abs() < 0.1);
    assert!((first.x + first.w - 200.0 + last.x - 200.0).abs() < 0.2);
}

#[test]
fn a_headline_bends_with_its_path() {
    // A thin line as long as a word, as over Devanagari.
    let mut headline = square(0., 0., 120., 1.);
    headline.bends = true;
    let made = bend(
        warp("textCircle").unwrap(),
        FRAME,
        &[],
        &[line(vec![headline], 1.)],
        0.5,
    );
    let points = made[0][0].iter().filter_map(|c| match c {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some(*p),
        _ => None,
    });
    for p in points {
        let far = ((p.x - 200.0) / 100.0).hypot((p.y - 90.0) / 40.0);
        assert!((0.99..1.04).contains(&far), "{p:?} is not on the oval");
    }
}

#[test]
fn every_warp_takes_any_text() {
    assert_eq!(warp_names().len(), 40);
    let odd = Piece {
        cmds: vec![PathCmd::LineTo(Point::new(f32::NAN, 1e30)), PathCmd::Close],
        x: (f32::INFINITY, 0.0),
        bends: true,
    };
    let texts = [
        vec![],
        vec![line(vec![], 0.0)],
        vec![line(vec![square(0., 0., 5., 5.)], 5.); 7],
        vec![line(vec![square(0., 0., 0., 0.)], 0.)],
        vec![line(vec![odd], 0.0)],
    ];
    for name in warp_names() {
        for text in &texts {
            for frame in [FRAME, Rect::default(), Rect::new(0.0, 0.0, 300.0, 0.0)] {
                let made = bend(warp(name).unwrap(), frame, &[], text, 0.5);
                assert_eq!(made.len(), text.len(), "{name}");
                for (m, t) in made.iter().zip(text) {
                    assert_eq!(m.len(), t.pieces.len(), "{name}");
                }
            }
        }
    }
}
