use ed_model::slides::TransitionKind;

use super::*;
use crate::transitions_list::{OFFERED, key_of, kind_of, place_of};

const RATIO: f32 = 16.0 / 9.0;

fn keys() -> impl Iterator<Item = &'static str> {
    OFFERED.iter().flat_map(|o| o.options).map(|o| o.1)
}

const OLD: u32 = 0x0000FF;
const NEW: u32 = 0xFF0000;

/// How much of the screen shows the new slide's color, 0 to 1.
fn new_part(key: &str, k: f32) -> f32 {
    let n = (64, 36);
    let mut cells = vec![(0.0f32, 0.0f32); n.0 * n.1];
    for p in pieces(key, k, RATIO, 0) {
        for (i, c) in cells.iter_mut().enumerate() {
            let (x, y) = (
                ((i % n.0) as f32 + 0.5) / n.0 as f32,
                ((i / n.0) as f32 + 0.5) / n.1 as f32,
            );
            if x >= p.to.x && x < p.to.x + p.to.w && y >= p.to.y && y < p.to.y + p.to.h {
                let (old, new) = match p.of {
                    Of::Old | Of::OldGround => (1.0, 0.0),
                    Of::New | Of::NewGround => (0.0, 1.0),
                    Of::OldDark | Of::NewDark | Of::Color(_) => (0.0, 0.0),
                };
                let rest = 1.0 - p.alpha;
                *c = (c.0 * rest + old * p.alpha, c.1 * rest + new * p.alpha);
            }
        }
    }
    cells.iter().map(|c| c.1).sum::<f32>() / cells.len() as f32
}

#[test]
fn every_transition_begins_with_the_old_slide_and_ends_with_the_new() {
    let mut wrong = Vec::new();
    for key in keys() {
        let (begins, ends) = (new_part(key, 0.0), new_part(key, 1.0));
        if begins >= 0.03 || ends <= 0.97 {
            wrong.push((key, begins, ends));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn pieces_are_few_and_stay_in_bounds() {
    let mut out = Vec::new();
    for key in keys() {
        for i in 0..=20 {
            let all = pieces(key, i as f32 / 20.0, RATIO, 7);
            assert!(all.len() <= 6_000, "{key}: {}", all.len());
            for p in all {
                for v in [p.from.x, p.from.y, p.to.x, p.to.y, p.to.w, p.to.h] {
                    assert!(v.is_finite(), "{key}");
                }
                assert!((0.0..=1.0).contains(&p.alpha), "{key} {}", p.alpha);
                assert!((0.0..=1.0).contains(&p.shade), "{key} {}", p.shade);
                if p.from.x < -0.001 || p.from.x + p.from.w > 1.001 {
                    out.push(key);
                }
            }
        }
    }
    out.dedup();
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn a_wipe_uncovers_from_its_side() {
    // To the left: the right part is new.
    let cells = picture("wipe dir=l", (10, 1), OLD, NEW);
    assert_eq!((cells[0], cells[9]), (OLD, NEW));
    let cells = picture("wipe dir=r", (10, 1), OLD, NEW);
    assert_eq!((cells[0], cells[9]), (NEW, OLD));
    let cells = picture("wipe dir=d", (1, 10), OLD, NEW);
    assert_eq!((cells[0], cells[9]), (NEW, OLD));
}

#[test]
fn a_split_opens_from_the_middle() {
    let cells = picture("split orient=vert dir=out", (9, 1), OLD, NEW);
    assert_eq!((cells[0], cells[4], cells[8]), (OLD, NEW, OLD));
    let cells = picture("split orient=vert dir=in", (9, 1), OLD, NEW);
    assert_eq!((cells[0], cells[4], cells[8]), (NEW, OLD, NEW));
}

#[test]
fn a_clock_has_done_a_quarter_after_a_quarter() {
    let part = |key, k| new_part(key, k);
    assert!((part("wheel spokes=1", 0.25) - 0.25).abs() < 0.03);
    assert!((part("wheel spokes=4", 0.5) - 0.5).abs() < 0.04);
    // The first quarter of a clock is at the top right.
    let cells = picture("wheel spokes=1", (20, 20), OLD, NEW);
    assert_eq!((cells[5 * 20 + 14], cells[5 * 20 + 5]), (NEW, OLD));
}

#[test]
fn a_push_moves_both_the_same_way() {
    let all = pieces("push dir=u", 0.5, RATIO, 0);
    // The new slide is right below the old one.
    assert!((all[0].to.y + 1.0 - all[1].to.y).abs() < 1e-5);
    assert!(all[0].to.y < 0.0);
}

#[test]
fn half_of_a_cube_shows_both_sides_and_hides_none() {
    let all = pieces("prism dir=l", 0.5, RATIO, 0);
    let wide = |of: Of| {
        let of = all.iter().filter(|p| p.of == of);
        of.map(|p| p.to.w).sum::<f32>()
    };
    assert!((wide(Of::Old) - wide(Of::New)).abs() < 0.02);
    // Turning to the left brings the new side from the right.
    let first = |of: Of| all.iter().filter(move |p| p.of == of).map(|p| p.to.x);
    assert!(first(Of::Old).fold(1.0, f32::min) < first(Of::New).fold(1.0, f32::min));
}

#[test]
fn keys_lead_back_to_their_place() {
    for (i, o) in OFFERED.iter().enumerate() {
        for (j, (_, key)) in o.options.iter().enumerate() {
            let kind = kind_of(key);
            assert_eq!(key_of(&kind).as_deref(), Some(*key));
            assert_eq!(place_of(&kind), Some((i, j)), "{key}");
        }
    }
    // As PowerPoint writes them, without the usual settings.
    let other = |name: &str| TransitionKind::Other {
        name: name.into(),
        raw: "".into(),
    };
    let place = |name: &str| {
        let (i, j) = place_of(&other(name)).unwrap();
        (OFFERED[i].name, OFFERED[i].options[j].0)
    };
    assert_eq!(place("split orient=vert"), ("Split", "Vertical Out"));
    assert_eq!(place("cover"), ("Cover", "From Right"));
    assert_eq!(place("prism"), ("Cube", "From Right"));
    assert_eq!(place("zoom"), ("Shape", "Out"));
    assert_eq!(place("wheel"), ("Clock", "Four Hands"));
    assert_eq!(place("doors"), ("Doors", "Horizontal"));
    assert_eq!(place_of(&other("something new")), None);
    assert_eq!(place_of(&TransitionKind::None), None);
}

#[test]
fn unknown_keys_fade() {
    for key in ["", "x", "= =", "नयाँ dir=l", "prstTrans prst=new"] {
        assert_eq!(pieces(key, 0.5, RATIO, 0).len(), 2);
    }
    // Damaged numbers do no harm.
    pieces("wheel spokes=999999999", 0.5, f32::NAN.max(1.0), 0);
}
