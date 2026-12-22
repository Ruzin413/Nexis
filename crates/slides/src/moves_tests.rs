use super::*;
use ed_pptx::effects::{effect, markup};

const HOME: Place = Place {
    x: 0.25,
    y: 0.5,
    w: 0.2,
    h: 0.1,
};
const NOW: Place = Place { x: 0.75, ..HOME };
/// 200 by 72 in the middle of a slide of 1000 by 720.
const FRAME: Rect = Rect {
    x: 400.0,
    y: 324.0,
    w: 200.0,
    h: 72.0,
};

fn at(preset: (&'static str, u32, u32), ms: u32) -> (Shown, bool) {
    let e = effect(markup(preset).unwrap()).unwrap();
    let (mut s, mut seen) = (Shown::default(), preset.0 != "entr");
    let rgb = |c: &Color| match c {
        Color::Rgb(v) => *v,
        _ => 0x112233,
    };
    let size = (1000.0, 720.0);
    play(&e, (ms, e.long), FRAME, size, &rgb, &mut s, &mut seen);
    (s, seen)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01 * b.abs().max(1.0)
}

#[test]
fn formulas_are_worked_out() {
    let v = |f| value(f, HOME, NOW, 0.5);
    assert_eq!(v("#ppt_x"), Some(0.25));
    assert_eq!(v("ppt_x"), Some(0.75));
    assert!(near(v("0-#ppt_w/2").unwrap(), -0.1));
    assert!(near(v("1+ppt_h/2").unwrap(), 1.05));
    // The sine of a right angle is 1.
    assert!(near(v("#ppt_y-sin(pi*$)/4").unwrap(), 0.25));
    let size = v("(6*min(max(#ppt_w*#ppt_h,.3),1)-7.4)/-.7*#ppt_w").unwrap();
    // (6 * 0.3 - 7.4) / -0.7 * 0.2
    assert!(near(size, 1.6));
    assert!(near(v("ppt_x+-0.2*(-1e-1)").unwrap(), 0.77));
    for bad in ["", "ppt", "1+", "sin(1", "2 3", "#", "1/0", "max(1)"] {
        assert_eq!(v(bad), None, "{bad}");
    }
    assert_eq!(v(&"(".repeat(100_000)), None);
}

#[test]
fn time_gets_faster_and_slower() {
    // Half of the time faster, half slower: the middle is the middle.
    assert_eq!(eased(0.5, 0.5, 0.5), 0.5);
    assert_eq!(eased(0.25, 0.5, 0.5), 0.125);
    assert_eq!((eased(0.0, 1.0, 0.0), eased(1.0, 1.0, 0.0)), (0.0, 1.0));
    assert_eq!(eased(0.5, 1.0, 0.0), 0.25);
    assert_eq!(eased(0.3, 0.0, 0.0), 0.3);
}

#[test]
fn effects_move_as_in_the_show() {
    // Spin: once around in two seconds.
    let (s, seen) = at(("emph", 8, 0), 500);
    assert!(near(s.turn, 90.0) && seen);
    assert!(near(at(("emph", 8, 0), 2000).0.turn, 360.0));
    // Grow: to one and a half.
    assert!(near(at(("emph", 6, 0), 1000).0.sx, 1.25));
    assert!(near(at(("emph", 6, 0), 9000).0.sy, 1.5));
    // The path to the right: a quarter of the slide.
    let (s, _) = at(("path", 63, 0), 9000);
    assert!(near(s.dx, 250.0) && s.dy == 0.0);
    // Half way of a path that is slow at both ends is the middle.
    assert!(near(at(("path", 63, 0), 1000).0.dx, 125.0));
    // Wipe from the bottom.
    let (s, seen) = at(("entr", 22, 4), 250);
    assert_eq!(s.mask, Some(("wipe dir=u", 0.5)));
    assert!(seen && !at(("exit", 22, 4), 500).1);
    // On the way out what is at the bottom goes first.
    let (s, _) = at(("exit", 22, 4), 125);
    assert_eq!(s.mask, Some(("wipe dir=d", 0.75)));
    // Basic zoom in from nothing.
    let (s, _) = at(("entr", 23, 16), 250);
    assert!(near(s.sx, 0.5) && near(s.sy, 0.5));
    // The new color of a fill.
    let (s, _) = at(("emph", 1, 2), 1000);
    assert_eq!(s.tints[0], Some((Tint::To(0x112233), 0.5)));
}

#[test]
fn every_effect_ends_where_it_should() {
    let lines = include_str!("../../pptx/src/effects.txt").lines();
    let mut n = 0;
    for line in lines {
        let parts: Vec<&str> = line.splitn(4, ' ').collect();
        let (id, option) = (parts[1].parse().unwrap(), parts[2].parse().unwrap());
        let class = match parts[0] {
            "entr" => "entr",
            "exit" => "exit",
            "emph" => "emph",
            _ => "path",
        };
        let long = effect(parts[3]).unwrap().long;
        for ms in (0..=20).map(|i| long * i / 20) {
            let (s, _) = at((class, id, option), ms);
            let all = [s.alpha, s.dx, s.dy, s.sx, s.sy, s.turn, s.shear];
            assert!(all.iter().all(|v| v.is_finite()), "{class} {id} {ms}");
        }
        let (s, seen) = at((class, id, option), long + 1000);
        n += 1;
        match class {
            // In its place, whole.
            "entr" => {
                assert!(seen, "{id} {option}");
                let close = near(s.sx, 1.0) && near(s.sy, 1.0) && near(s.alpha, 1.0);
                // Credits roll on, off the slide.
                let there = s.dx.abs() < 1.0 && s.dy.abs() < 1.0 || id == 28;
                let straight = near(s.turn.rem_euclid(360.0), 0.0);
                assert!(close && there && straight, "{id} {option}: {s:?}");
                assert_eq!(s.mask, None, "{id} {option}");
            }
            "exit" => assert!(!seen, "{id} {option}"),
            _ => assert!(seen, "{class} {id}"),
        }
    }
    assert!(n > 250);
}

#[test]
fn colors_go_to_others() {
    assert_eq!(tinted(0x000000, (Tint::To(0xFF8000), 0.5)), 0x804000);
    // A third around the circle: red gets green.
    assert_eq!(tinted(0xFF0000, (Tint::By(120.0, 0.0, 0.0), 1.0)), 0x00FF00);
    assert_eq!(tinted(0x808080, (Tint::By(120.0, 0.0, 0.0), 1.0)), 0x808080);
}
