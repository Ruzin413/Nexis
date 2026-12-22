use super::*;

#[test]
fn every_preset_has_markup_that_can_be_read() {
    let mut n = 0;
    for line in include_str!("effects.txt").lines() {
        let (head, raw) = line.split_at(line.find('<').unwrap());
        let e = effect(raw).unwrap();
        // Letters bold, underlined or set in another color: nothing here
        // shows that, and those effects are not offered.
        let letters = [10, 15, 16, 18, 31].map(|id| format!("emph {id} 0 "));
        assert!(
            !e.tracks.is_empty() || letters.iter().any(|l| l == head),
            "{head}"
        );
        let of = preset(raw).unwrap();
        assert_eq!(head.trim_end(), format!("{} {} {}", of.0, of.1, of.2));
        assert_eq!(markup(of), Some(raw));
        n += 1;
    }
    assert_eq!(n, 271);
    assert_eq!(markup(("entr", 999, 0)), None);
}

#[test]
fn tracks_say_what_happens() {
    let e = effect(markup(("emph", 26, 0)).unwrap()).unwrap();
    assert_eq!((e.long, e.times, e.stays), (500, 1.0, true));
    assert_eq!(e.tracks.len(), 2);
    let fade = &e.tracks[0];
    assert!(matches!(&fade.act, Act::Mask { filter, out: true } if filter == "fade"));
    assert_eq!(fade.bend, [(0.0, 0.0), (0.2, 0.5), (0.8, 0.5), (1.0, 0.0)]);
    let grow = &e.tracks[1];
    assert!(grow.back && grow.stays && grow.long == 250);
    let to = Act::Scale {
        from: (1.0, 1.0),
        to: (1.05, 1.05),
    };
    assert_eq!(grow.act, to);
}

#[test]
fn paths_become_points() {
    let ends = |p| {
        let all = path_points(p);
        (all.len(), all.last().copied().unwrap_or_default())
    };
    assert_eq!(ends("M 0 0 L 0.25 0 E"), (2, (0.25, 0.0)));
    assert_eq!(ends("M 0 0 L 0.25 0 L 0.25 0.25 Z"), (4, (0.0, 0.0)));
    assert_eq!(ends("M0,0 l.1 .2 l.1 .2"), (3, (0.2, 0.4)));
    assert_eq!(ends("M 0 0 C 0 1 1 1 1 0"), (17, (1.0, 0.0)));
    // The middle of that curve is three quarters down.
    assert_eq!(path_points("M 0 0 C 0 1 1 1 1 0")[8], (0.5, 0.75));
    assert_eq!(ends("M 1e-1 0 L 2.5E-1 0 E").1, (0.25, 0.0));
    for odd in ["", "C 1 2", "Q 1 2 3 4", "L", "é ॐ", "M x y"] {
        path_points(odd);
    }
}

#[test]
fn times_are_stretched_together() {
    let raw = markup(("entr", 26, 0)).unwrap();
    let (a, b) = (
        effect(raw).unwrap(),
        effect(&stretch(raw, 2.0).unwrap()).unwrap(),
    );
    assert!(a.long.abs_diff(b.long / 2) <= 1);
    assert_eq!(a.tracks.len(), b.tracks.len());
    for (a, b) in a.tracks.iter().zip(&b.tracks) {
        assert!((a.from * 2).abs_diff(b.from) <= 1);
    }
}

mod random {
    use super::super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn nothing_in_markup_makes_it_panic(s in ".{0,200}", at in 0usize..270, cut in 0usize..3000) {
            effect(&s);
            path_points(&s);
            preset(&s);
            let raw = include_str!("effects.txt").lines().nth(at).unwrap();
            let raw = &raw[raw.find('<').unwrap()..];
            let mut damaged = raw.to_string();
            damaged.insert_str(cut.min(raw.len()), &s.replace(|c: char| !c.is_ascii(), "\""));
            effect(&damaged);
            stretch(&damaged, 3.0).ok();
        }
    }
}
