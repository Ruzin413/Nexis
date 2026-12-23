//! What the effects are called, by the class and number they have in a file:
//! those offered and those that only files of others have.

const ENTRANCES: [(u32, &str); 52] = [
    (1, "Appear"),
    (2, "Fly In"),
    (3, "Blinds"),
    (4, "Box"),
    (5, "Checkerboard"),
    (6, "Circle"),
    (7, "Crawl In"),
    (8, "Diamond"),
    (9, "Dissolve In"),
    (10, "Fade"),
    (11, "Flash Once"),
    (12, "Peek In"),
    (13, "Plus"),
    (14, "Random Bars"),
    (15, "Spiral In"),
    (16, "Split"),
    (17, "Stretch"),
    (18, "Strips"),
    (19, "Basic Swivel"),
    (20, "Wedge"),
    (21, "Wheel"),
    (22, "Wipe"),
    (23, "Basic Zoom"),
    (25, "Boomerang"),
    (26, "Bounce"),
    (27, "Color Typewriter"),
    (28, "Credits"),
    (29, "Ease In"),
    (30, "Float"),
    (31, "Grow & Turn"),
    (34, "Light Speed"),
    (35, "Pinwheel"),
    (37, "Rise Up"),
    (38, "Drop"),
    (39, "Thread"),
    (40, "Unfold"),
    (41, "Whip"),
    (42, "Float In"),
    (43, "Center Revolve"),
    (44, "Fade & Swivel"),
    (45, "Swivel"),
    (47, "Float Down"),
    (48, "Sling"),
    (49, "Spinner"),
    (50, "Compress"),
    (51, "Zip"),
    (52, "Curve Up"),
    (53, "Zoom"),
    (54, "Glide"),
    (55, "Expand"),
    (56, "Flip"),
    (58, "Fold"),
];

const EXITS: [(u32, &str); 52] = [
    (1, "Disappear"),
    (2, "Fly Out"),
    (3, "Blinds Out"),
    (4, "Box Out"),
    (5, "Checkerboard Out"),
    (6, "Circle Out"),
    (7, "Crawl Out"),
    (8, "Diamond Out"),
    (9, "Dissolve Out"),
    (10, "Fade Out"),
    (11, "Flash Once Out"),
    (12, "Peek Out"),
    (13, "Plus Out"),
    (14, "Random Bars Out"),
    (15, "Spiral Out"),
    (16, "Split Out"),
    (17, "Collapse"),
    (18, "Strips Out"),
    (19, "Basic Swivel Out"),
    (20, "Wedge Out"),
    (21, "Wheel Out"),
    (22, "Wipe Out"),
    (23, "Basic Zoom Out"),
    (25, "Boomerang Out"),
    (26, "Bounce Out"),
    (27, "Color Typewriter Out"),
    (28, "Credits Out"),
    (29, "Ease Out"),
    (30, "Float Out"),
    (31, "Shrink & Turn"),
    (34, "Light Speed Out"),
    (35, "Pinwheel Out"),
    (37, "Sink Down"),
    (38, "Drop Out"),
    (39, "Thread Out"),
    (40, "Unfold Out"),
    (41, "Whip Out"),
    (42, "Float Out"),
    (43, "Center Revolve Out"),
    (44, "Fade & Swivel Out"),
    (45, "Swivel Out"),
    (47, "Float Down Out"),
    (48, "Sling Out"),
    (49, "Spinner Out"),
    (50, "Compress Out"),
    (51, "Zip Out"),
    (52, "Curve Up Out"),
    (53, "Zoom Out"),
    (54, "Glide Out"),
    (55, "Contract"),
    (56, "Flip Out"),
    (58, "Fold Out"),
];

const EMPHASES: [(u32, &str); 31] = [
    (1, "Fill Color"),
    (2, "Change Font"),
    (3, "Font Color"),
    (4, "Font Size"),
    (5, "Font Style"),
    (6, "Grow"),
    (7, "Line Color"),
    (8, "Spin"),
    (9, "Transparency"),
    (10, "Bold Flash"),
    (14, "Blast"),
    (15, "Bold Reveal"),
    (16, "Brush Color"),
    (18, "Underline"),
    (19, "Object Color"),
    (20, "Color Wave"),
    (21, "Opposite Color"),
    (22, "Opposite Color 2"),
    (23, "Contrasting Color"),
    (24, "Darken"),
    (25, "Desaturate"),
    (26, "Pulse"),
    (27, "Color Pulse"),
    (28, "Grow with Color"),
    (30, "Lighten"),
    (31, "Style Emphasis"),
    (32, "Teeter"),
    (33, "Vertical Highlight"),
    (34, "Wave"),
    (35, "Blink"),
    (36, "Shimmer"),
];

const PATHS: [(u32, &str); 65] = [
    (0, "Custom Path"),
    (1, "Circle Path"),
    (2, "Right Triangle"),
    (3, "Diamond Path"),
    (4, "Hexagon"),
    (5, "5-Point Star"),
    (6, "Crescent"),
    (7, "Square Path"),
    (8, "Trapezoid"),
    (9, "Heart"),
    (10, "Octagon"),
    (11, "6-Point Star"),
    (12, "Oval"),
    (13, "Triangle Path"),
    (14, "Parallelogram"),
    (15, "Pentagon"),
    (16, "4-Point Star"),
    (17, "8-Point Star"),
    (18, "Teardrop"),
    (19, "Pointy Star"),
    (20, "Curved Square"),
    (21, "Curved X"),
    (22, "Upright Eight"),
    (23, "Curvy Star"),
    (24, "Loops"),
    (25, "Buzz Saw"),
    (26, "Figure Eight"),
    (27, "Peanut"),
    (28, "Figure 8 Four"),
    (29, "Neutron"),
    (30, "Swoosh"),
    (31, "Bean"),
    (32, "Plus Path"),
    (33, "Inverted Triangle"),
    (34, "Inverted Square"),
    (35, "Line Left"),
    (36, "Turn Right"),
    (37, "Arc Down"),
    (38, "Zigzag"),
    (39, "S Curve 2"),
    (40, "Sine Wave"),
    (41, "Bounce Left"),
    (42, "Line Down"),
    (43, "Turn Up"),
    (44, "Arc Up"),
    (45, "Heartbeat"),
    (46, "Spiral Right"),
    (47, "Wave Path"),
    (48, "Curvy Left"),
    (49, "Diagonal Down"),
    (50, "Turn Down"),
    (51, "Arc Left"),
    (52, "Funnel"),
    (53, "Spring"),
    (54, "Bounce Right"),
    (55, "Spiral Left"),
    (56, "Diagonal Up"),
    (57, "Turn Up Right"),
    (58, "Arc Right"),
    (59, "S Curve 1"),
    (60, "Decaying Wave"),
    (61, "Curvy Right"),
    (62, "Stairs Down"),
    (63, "Line Right"),
    (64, "Line Up"),
];

/// The name of an effect; one without a known number has that of its class.
pub fn name(class: &str, id: u32) -> &'static str {
    let (all, other): (&[(u32, &str)], _) = match class {
        "entr" => (&ENTRANCES, "Entrance"),
        "exit" => (&EXITS, "Exit"),
        "emph" => (&EMPHASES, "Emphasis"),
        "path" => (&PATHS, "Motion Path"),
        "mediacall" => (&[(1, "Play"), (2, "Pause"), (3, "Stop")], "Play or Stop"),
        _ => (&[], "Effect"),
    };
    match all.binary_search_by_key(&id, |n| n.0) {
        Ok(i) => all[i].1,
        Err(_) => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_by_class_and_number() {
        for all in [&ENTRANCES[..], &EXITS, &EMPHASES, &PATHS] {
            assert!(all.is_sorted_by_key(|n| n.0));
        }
        assert_eq!(name("path", 22), "Upright Eight");
        assert_eq!(name("path", 2), "Right Triangle");
        assert_eq!(name("exit", 31), "Shrink & Turn");
        assert_eq!(name("entr", 42), "Float In");
        assert_eq!(name("emph", 18), "Underline");
        assert_eq!(name("path", 900), "Motion Path");
        assert_eq!(name("entr", 900), "Entrance");
    }

    #[test]
    fn every_effect_with_markup_has_a_name() {
        for line in include_str!("effects.txt").lines() {
            let mut parts = line.split(' ');
            let (class, id) = (parts.next().unwrap(), parts.next().unwrap());
            let name = name(class, id.parse().unwrap());
            let none = ["Entrance", "Exit", "Emphasis", "Motion Path", "Effect"];
            assert!(!none.contains(&name), "{class} {id}");
        }
    }
}
