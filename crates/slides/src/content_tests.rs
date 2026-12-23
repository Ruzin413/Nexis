use super::*;

const RATIO: f32 = 16.0 / 9.0;

/// How a slide lay in the video: its turn, its place, and the moment.
type Seen = (&'static str, f32, Of, [f32; 3], [f32; 3]);

const SEEN: [Seen; 24] = [
    ("pan dir=l", 0.25, Of::Old, [0.0; 3], [-0.346, 0.0, 0.0]),
    ("pan dir=l", 0.6, Of::New, [0.0; 3], [0.146, 0.0, 0.0]),
    (
        "ferris dir=l",
        0.3,
        Of::Old,
        [-16.6, 1.9, 2.3],
        [0.031, 0.184, -0.211],
    ),
    (
        "ferris dir=l",
        0.8,
        Of::New,
        [5.4, -8.1, -5.3],
        [-0.078, -0.148, 0.233],
    ),
    (
        "conveyor dir=l",
        0.2,
        Of::Old,
        [0.0, 9.7, 0.0],
        [0.011, 0.0, 0.070],
    ),
    (
        "conveyor dir=l",
        0.45,
        Of::Old,
        [0.0, 15.3, 0.0],
        [-0.247, 0.0, 0.187],
    ),
    (
        "conveyor dir=l",
        0.6,
        Of::New,
        [0.0, 15.3, 0.0],
        [0.134, 0.0, 0.082],
    ),
    (
        "conveyor dir=l",
        0.75,
        Of::New,
        [0.0, 11.7, 0.0],
        [0.018, 0.0, 0.088],
    ),
    (
        "prism isContent=1",
        0.3,
        Of::Old,
        [0.0, 15.2, 0.0],
        [-0.176, 0.0, 0.132],
    ),
    (
        "prism isContent=1",
        0.5,
        Of::Old,
        [0.0, 36.4, 0.0],
        [-0.404, 0.0, 0.300],
    ),
    (
        "prism isContent=1",
        0.7,
        Of::Old,
        [0.0, 57.6, 0.0],
        [-0.577, 0.0, 0.429],
    ),
    (
        "prism dir=u isContent=1",
        0.45,
        Of::Old,
        [-30.5, 0.0, 0.0],
        [0.0, -0.195, 0.145],
    ),
    (
        "prism dir=u isContent=1",
        0.65,
        Of::Old,
        [-52.4, 0.0, 0.0],
        [0.0, -0.306, 0.226],
    ),
    (
        "prism isContent=1 isInverted=1",
        0.2,
        Of::Old,
        [0.0, -6.9, 0.0],
        [-0.088, 0.0, 0.176],
    ),
    (
        "prism isContent=1 isInverted=1",
        0.4,
        Of::Old,
        [0.0, -24.9, 0.0],
        [-0.310, 0.0, 0.408],
    ),
    (
        "prism isContent=1 isInverted=1",
        0.5,
        Of::Old,
        [0.0, -36.2, 0.0],
        [-0.433, 0.0, 0.392],
    ),
    (
        "prism dir=u isContent=1 isInverted=1",
        0.4,
        Of::Old,
        [24.4, 0.0, 0.0],
        [0.0, -0.175, 0.161],
    ),
    (
        "window dir=vert",
        0.45,
        Of::New,
        [0.0; 3],
        [0.0, 0.0, 0.618],
    ),
    (
        "window dir=vert",
        0.65,
        Of::New,
        [0.0; 3],
        [0.0, 0.0, 0.161],
    ),
    ("flythrough", 0.35, Of::Old, [0.0; 3], [0.0, 0.0, -0.254]),
    ("flythrough", 0.55, Of::New, [0.0; 3], [0.0, 0.0, 0.417]),
    ("flythrough", 0.8, Of::New, [0.0; 3], [0.0, 0.0, 0.081]),
    (
        "flythrough hasBounce=1",
        0.6,
        Of::New,
        [0.0; 3],
        [0.0, 0.0, 0.425],
    ),
    (
        "flythrough dir=out hasBounce=1",
        0.4,
        Of::Old,
        [0.0; 3],
        [0.0, 0.0, 0.272],
    ),
];

#[test]
fn slides_lie_where_they_did_in_powerpoint() {
    let mut wrong = Vec::new();
    for (key, k, of, turn, at) in SEEN {
        let all = sheets(key, k, RATIO);
        let own = all.iter().find(|s| s.of == of).unwrap();
        let seen = Sheet { turn, at, ..*own };
        let (own, seen) = (own.map(), seen.map());
        // The marks on the slide that were measured.
        for u in [0.21, 0.5, 0.79] {
            for v in [0.25, 0.5, 0.75] {
                let (a, b) = (Sheet::place(&own, u, v), Sheet::place(&seen, u, v));
                let (Some(a), Some(b)) = (a, b) else { continue };
                let on_screen = (0.0..=1.0).contains(&b.0) && (0.0..=1.0).contains(&b.1);
                // In hundredths of the screen.
                let off = (a.0 - b.0).abs().max((a.1 - b.1).abs()) * 100.0;
                if on_screen && off > 1.5 {
                    wrong.push((key, k, u, v, off));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_doors_of_the_window_open_as_measured() {
    // Turned and moved, of the doors at the left and at the top.
    for (k, degrees, near) in [
        (0.225, 10.8, -0.105),
        (0.325, 22.3, -0.219),
        (0.375, 29.0, -0.29),
    ] {
        for key in ["window dir=vert", "window dir=horz"] {
            let all = sheets(key, k, RATIO);
            let door = all.iter().find(|s| s.of == Of::Old).unwrap();
            let angle = door.turn.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!((angle - degrees).abs() < 1.0, "{key} {k}: {angle}");
            // The hinge has come nearer, the middle goes back.
            let long = if key.ends_with("vert") {
                0.5
            } else {
                0.5 / RATIO
            };
            let hinge = door.at[2] - long * angle.to_radians().sin();
            assert!((hinge - near).abs() < 0.01, "{key} {k}: {hinge}");
        }
    }
}

#[test]
fn what_flies_past_is_gone_when_it_reaches_the_eye() {
    // White that showed through the red squares, of 230.
    for (k, white) in [(0.2, 21.0), (0.3, 49.0), (0.4, 88.0), (0.5, 139.0)] {
        for key in ["window dir=vert", "flythrough", "flythrough dir=out"] {
            let all = sheets(key, k, RATIO);
            let old = all.iter().find(|s| s.of == Of::Old).unwrap();
            assert!((230.0 * (1.0 - old.alpha) - white).abs() < 3.0, "{key} {k}");
        }
    }
    let late = sheets("flythrough", 0.7, RATIO);
    assert_eq!(late.iter().find(|s| s.of == Of::Old).unwrap().alpha, 0.0);
}

#[test]
fn the_next_side_shows_only_when_it_faces_us() {
    let seen = |key: &str, k: f32| -> Vec<Of> {
        let mut all = pieces(key, k, RATIO);
        all.drain(..2);
        let mut all: Vec<Of> = all.into_iter().map(|p| p.of).collect();
        all.dedup();
        all.retain(|o| matches!(o, Of::Old | Of::New));
        all
    };
    // The drum had turned a fifth of its way when it came in sight.
    assert_eq!(seen("prism isContent=1", 0.15), [Of::Old]);
    assert_eq!(seen("prism isContent=1", 0.25).len(), 2);
    // How far in the line around the old slide on the belt was, that is 40
    // of 960 from its edge, until it was gone.
    let line = |k: f32| {
        let all = sheets("conveyor dir=l", k, RATIO);
        let old = all.iter().find(|s| s.of == Of::Old).unwrap();
        Sheet::place(&old.map(), 920.0 / 960.0, 0.5).unwrap().0 * 960.0
    };
    for (k, far) in [(0.7, 41.0), (0.725, 27.5), (0.75, 13.5), (0.775, 0.5)] {
        assert!((line(k) - far).abs() < 3.0, "{k}: {}", line(k));
    }
    assert!(line(0.8) < 0.0 && line(0.9) < 0.0);
}

#[test]
fn the_background_never_moves() {
    let keys = [
        "pan dir=u",
        "ferris dir=r",
        "conveyor dir=r",
        "window",
        "prism dir=d isContent=1",
        "prism isContent=true isInverted=true",
        "flythrough hasBounce=1",
    ];
    for key in keys {
        assert!(keeps_ground(key), "{key}");
        for k in [0.0, 0.3, 0.5, 1.0] {
            let all = pieces(key, k, RATIO);
            let whole = |of: Of| {
                all.iter()
                    .any(|p| p.of == of && p.to == ALL && p.from == ALL)
            };
            assert!(whole(Of::OldGround) && whole(Of::NewGround), "{key}");
        }
        // Both ends are the slides themselves.
        for (k, of) in [(0.0, Of::Old), (1.0, Of::New)] {
            for s in sheets(key, k, RATIO).iter().filter(|s| s.of == of) {
                let map = s.map();
                for (u, v) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
                    let (x, y) = Sheet::place(&map, u, v).unwrap();
                    assert!(
                        (x - u).abs() < 1e-3 && (y - v).abs() < 1e-3,
                        "{key} {x} {y}"
                    );
                }
            }
        }
    }
    for key in [
        "push",
        "prism",
        "warp",
        "doors",
        "gallery",
        "",
        "prism isContent=0",
    ] {
        assert!(!keeps_ground(key), "{key}");
    }
}
