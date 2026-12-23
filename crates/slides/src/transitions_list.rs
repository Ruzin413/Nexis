//! The transitions offered, with their settings. The names in a key are the
//! file format's, and so are the keys PowerPoint writes for these.

use ed_model::slides::{MoveDirection, TransitionKind};

use crate::transitions::Key;

/// One transition of the gallery.
#[derive(Debug)]
pub struct Offered {
    pub name: &'static str,
    /// Stands above those of its kind.
    pub group: &'static str,
    pub help: &'static str,
    /// Milliseconds it takes unless told otherwise.
    pub time: u32,
    /// Its settings by name. The first is what it begins with.
    pub options: &'static [(&'static str, &'static str)],
}

const fn offer(
    group: &'static str,
    name: &'static str,
    help: &'static str,
    time: u32,
    options: &'static [(&'static str, &'static str)],
) -> Offered {
    Offered {
        name,
        group,
        help,
        time,
        options,
    }
}

const SUBTLE: &str = "Subtle";
const LIVELY: &str = "Lively";
const MOVING: &str = "Moving Content";

macro_rules! sides {
    ($name:literal) => {
        &[
            ("From Right", concat!($name, " dir=l")),
            ("From Left", concat!($name, " dir=r")),
            ("From Bottom", concat!($name, " dir=u")),
            ("From Top", concat!($name, " dir=d")),
        ]
    };
}

macro_rules! left_right {
    ($name:literal) => {
        &[
            ("From Right", concat!($name, " dir=l")),
            ("From Left", concat!($name, " dir=r")),
        ]
    };
}

macro_rules! eight {
    ($name:literal) => {
        &[
            ("From Right", concat!($name, " dir=l")),
            ("From Left", concat!($name, " dir=r")),
            ("From Bottom", concat!($name, " dir=u")),
            ("From Top", concat!($name, " dir=d")),
            ("From Bottom-Right", concat!($name, " dir=lu")),
            ("From Bottom-Left", concat!($name, " dir=ru")),
            ("From Top-Right", concat!($name, " dir=ld")),
            ("From Top-Left", concat!($name, " dir=rd")),
        ]
    };
}

macro_rules! two_ways {
    ($name:literal) => {
        &[
            ("To the Left", concat!("prstTrans prst=", $name)),
            ("To the Right", concat!("prstTrans prst=", $name, " invX=1")),
        ]
    };
}

/// Every transition offered but none at all.
pub const OFFERED: [Offered; 48] = [
    offer(
        SUBTLE,
        "Morph",
        "What both slides have moves and changes from one to the other.",
        2000,
        &[
            ("Objects", "morph option=byObject"),
            ("Words", "morph option=byWord"),
            ("Characters", "morph option=byChar"),
        ],
    ),
    offer(
        SUBTLE,
        "Fade",
        "The slide appears slowly over the one before.",
        700,
        &[("Smoothly", "fade"), ("Through Black", "fade thruBlk=1")],
    ),
    offer(
        SUBTLE,
        "Push",
        "The slide pushes the one before off the screen.",
        1000,
        &[
            ("From Bottom", "push dir=u"),
            ("From Left", "push dir=r"),
            ("From Right", "push dir=l"),
            ("From Top", "push dir=d"),
        ],
    ),
    offer(
        SUBTLE,
        "Wipe",
        "The slide is uncovered from one side to the other.",
        1000,
        &[
            ("From Right", "wipe dir=l"),
            ("From Top", "wipe dir=d"),
            ("From Left", "wipe dir=r"),
            ("From Bottom", "wipe dir=u"),
            ("From Top-Right", "strips dir=ld"),
            ("From Bottom-Right", "strips dir=lu"),
            ("From Top-Left", "strips dir=rd"),
            ("From Bottom-Left", "strips dir=ru"),
        ],
    ),
    offer(
        SUBTLE,
        "Split",
        "The slide opens from the middle, or closes on it.",
        1500,
        &[
            ("Vertical Out", "split orient=vert dir=out"),
            ("Vertical In", "split orient=vert dir=in"),
            ("Horizontal Out", "split orient=horz dir=out"),
            ("Horizontal In", "split orient=horz dir=in"),
        ],
    ),
    offer(
        SUBTLE,
        "Reveal",
        "One slide drifts away while the other comes.",
        3400,
        &[
            ("From Right", "reveal"),
            ("From Left", "reveal dir=r"),
            ("Through Black From Right", "reveal thruBlk=1"),
            ("Through Black From Left", "reveal thruBlk=1 dir=r"),
        ],
    ),
    offer(
        SUBTLE,
        "Cut",
        "The slide is there at once.",
        100,
        &[("At Once", "cut"), ("Through Black", "cut thruBlk=1")],
    ),
    offer(
        SUBTLE,
        "Random Bars",
        "The slide appears in thin bars.",
        1000,
        &[
            ("Vertical", "randomBar dir=vert"),
            ("Horizontal", "randomBar dir=horz"),
        ],
    ),
    offer(
        SUBTLE,
        "Shape",
        "The slide grows out of a shape, or into one.",
        1000,
        &[
            ("Circle", "circle"),
            ("Diamond", "diamond"),
            ("Plus", "plus"),
            ("In", "zoom dir=in"),
            ("Out", "zoom dir=out"),
        ],
    ),
    offer(
        SUBTLE,
        "Uncover",
        "The slide before moves away from this one.",
        1000,
        eight!("pull"),
    ),
    offer(
        SUBTLE,
        "Cover",
        "The slide moves over the one before.",
        1000,
        eight!("cover"),
    ),
    offer(
        SUBTLE,
        "Flash",
        "A white flash, and the slide is there.",
        950,
        &[("White", "flash")],
    ),
    offer(
        LIVELY,
        "Fall Over",
        "The slide before falls down like a board.",
        2000,
        two_ways!("fallOver"),
    ),
    offer(
        LIVELY,
        "Drape",
        "The slide before is drawn aside as a cloth.",
        1250,
        two_ways!("drape"),
    ),
    offer(
        LIVELY,
        "Curtains",
        "The slide before opens as two curtains.",
        3000,
        &[("Curtains", "prstTrans prst=curtains")],
    ),
    offer(
        LIVELY,
        "Wind",
        "The slide before is blown away.",
        2000,
        two_ways!("wind"),
    ),
    offer(
        LIVELY,
        "Prestige",
        "The slide before comes apart softly.",
        2000,
        &[("Prestige", "prstTrans prst=prestige")],
    ),
    offer(
        LIVELY,
        "Fracture",
        "The slide before breaks into pieces.",
        2000,
        &[("Fracture", "prstTrans prst=fracture")],
    ),
    offer(
        LIVELY,
        "Crush",
        "The slide before is crushed to nothing.",
        2000,
        &[("Crush", "prstTrans prst=crush")],
    ),
    offer(
        LIVELY,
        "Peel Off",
        "The slide before is peeled off.",
        1250,
        two_ways!("peelOff"),
    ),
    offer(
        LIVELY,
        "Page Curl",
        "The page is turned.",
        1250,
        &[
            ("Single Left", "prstTrans prst=pageCurlSingle"),
            ("Single Right", "prstTrans prst=pageCurlSingle invX=1"),
            ("Double Left", "prstTrans prst=pageCurlDouble"),
            ("Double Right", "prstTrans prst=pageCurlDouble invX=1"),
        ],
    ),
    offer(
        LIVELY,
        "Airplane",
        "The slide before flies off.",
        1250,
        &[
            ("To the Right", "prstTrans prst=airplane"),
            ("To the Left", "prstTrans prst=airplane invX=1"),
        ],
    ),
    offer(
        LIVELY,
        "Dissolve",
        "The slide appears in small squares.",
        1200,
        &[("Dissolve", "dissolve")],
    ),
    offer(
        LIVELY,
        "Checkerboard",
        "The slide appears in the squares of a board.",
        2500,
        &[
            ("From Left", "checker dir=horz"),
            ("From Top", "checker dir=vert"),
        ],
    ),
    offer(
        LIVELY,
        "Blinds",
        "The slide appears as if blinds were turned.",
        1600,
        &[
            ("Vertical", "blinds dir=vert"),
            ("Horizontal", "blinds dir=horz"),
        ],
    ),
    offer(
        LIVELY,
        "Clock",
        "A hand goes around and leaves the slide.",
        1000,
        &[
            ("Clockwise", "wheel spokes=1"),
            ("Counterclockwise", "wheelReverse spokes=1"),
            ("Wedge", "wedge"),
            ("Two Hands", "wheel spokes=2"),
            ("Four Hands", "wheel spokes=4"),
            ("Eight Hands", "wheel spokes=8"),
        ],
    ),
    offer(
        LIVELY,
        "Ripple",
        "The slide comes with a wave.",
        1400,
        &[
            ("From the Middle", "ripple"),
            ("From Bottom-Right", "ripple dir=rd"),
            ("From Top-Right", "ripple dir=ru"),
            ("From Top-Left", "ripple dir=lu"),
            ("From Bottom-Left", "ripple dir=ld"),
        ],
    ),
    offer(
        LIVELY,
        "Honeycomb",
        "The slide comes out of many cells.",
        4400,
        &[("Honeycomb", "honeycomb")],
    ),
    offer(
        LIVELY,
        "Glitter",
        "The slide comes in turning flakes.",
        3900,
        &[
            ("From Left", "glitter dir=r pattern=hexagon"),
            ("From Top", "glitter dir=d pattern=hexagon"),
            ("From Right", "glitter dir=l pattern=hexagon"),
            ("From Bottom", "glitter dir=u pattern=hexagon"),
        ],
    ),
    offer(
        LIVELY,
        "Vortex",
        "The slide before is drawn into the middle.",
        4000,
        sides!("vortex"),
    ),
    offer(
        LIVELY,
        "Shred",
        "The slides go through a shredder.",
        1000,
        &[
            ("Strips In", "shred"),
            ("Strips Out", "shred dir=out"),
            ("Pieces In", "shred pattern=rectangle"),
            ("Pieces Out", "shred pattern=rectangle dir=out"),
        ],
    ),
    offer(
        LIVELY,
        "Switch",
        "The slides change places in space.",
        1200,
        &[("Right", "switch dir=r"), ("Left", "switch dir=l")],
    ),
    offer(
        LIVELY,
        "Flip",
        "The slide is turned over.",
        1200,
        &[("Right", "flip dir=r"), ("Left", "flip dir=l")],
    ),
    offer(
        LIVELY,
        "Gallery",
        "The slides pass like pictures on a wall.",
        1600,
        left_right!("gallery"),
    ),
    offer(
        LIVELY,
        "Cube",
        "The slides are the sides of a cube.",
        1200,
        sides!("prism"),
    ),
    offer(
        LIVELY,
        "Doors",
        "The slide before opens like doors.",
        1400,
        &[
            ("Vertical", "doors dir=vert"),
            ("Horizontal", "doors dir=horz"),
        ],
    ),
    offer(
        LIVELY,
        "Box",
        "The slides are the walls of a room.",
        1600,
        &[
            ("From Right", "prism isInverted=1"),
            ("From Left", "prism dir=r isInverted=1"),
            ("From Bottom", "prism dir=u isInverted=1"),
            ("From Top", "prism dir=d isInverted=1"),
        ],
    ),
    offer(
        LIVELY,
        "Comb",
        "The slides slide past in strips.",
        1000,
        &[
            ("Horizontal", "comb dir=horz"),
            ("Vertical", "comb dir=vert"),
        ],
    ),
    offer(
        LIVELY,
        "Zoom",
        "The slide comes nearer, or goes farther away.",
        2000,
        &[("In", "warp dir=in"), ("Out", "warp")],
    ),
    offer(
        LIVELY,
        "News Flash",
        "The slide jumps out of the middle.",
        700,
        &[("News Flash", "newsflash")],
    ),
    offer(
        LIVELY,
        "Random",
        "Another transition for each slide.",
        1000,
        &[("Random", "random")],
    ),
    offer(
        MOVING,
        "Pan",
        "The view moves on to the next slide.",
        1000,
        &[
            ("From Bottom", "pan dir=u"),
            ("From Left", "pan dir=r"),
            ("From Right", "pan dir=l"),
            ("From Top", "pan dir=d"),
        ],
    ),
    offer(
        MOVING,
        "Ferris Wheel",
        "The slides go around on a wheel.",
        2000,
        left_right!("ferris"),
    ),
    offer(
        MOVING,
        "Conveyor",
        "The slides pass on a belt.",
        1600,
        left_right!("conveyor"),
    ),
    offer(
        MOVING,
        "Rotate",
        "What is on the slides turns in space.",
        2000,
        &[
            ("From Right", "prism isContent=1"),
            ("From Left", "prism dir=r isContent=1"),
            ("From Bottom", "prism dir=u isContent=1"),
            ("From Top", "prism dir=d isContent=1"),
        ],
    ),
    offer(
        MOVING,
        "Window",
        "The slide closes like two windows.",
        2000,
        &[
            ("Vertical", "window dir=vert"),
            ("Horizontal", "window dir=horz"),
        ],
    ),
    offer(
        MOVING,
        "Orbit",
        "What is on the slides turns around you.",
        1600,
        &[
            ("From Right", "prism isContent=1 isInverted=1"),
            ("From Left", "prism dir=r isContent=1 isInverted=1"),
            ("From Bottom", "prism dir=u isContent=1 isInverted=1"),
            ("From Top", "prism dir=d isContent=1 isInverted=1"),
        ],
    ),
    offer(
        MOVING,
        "Fly Through",
        "The view flies through one slide to the next.",
        800,
        &[
            ("In", "flythrough"),
            ("Out", "flythrough dir=out"),
            ("In With Bounce", "flythrough hasBounce=1"),
            ("Out With Bounce", "flythrough dir=out hasBounce=1"),
        ],
    ),
];

/// What a key leaves out and what it says instead: the file format's own.
const USUAL: [(&str, &str, &str); 16] = [
    ("morph", "option", "byObject"),
    ("push", "dir", "l"),
    ("wipe", "dir", "l"),
    ("strips", "dir", "lu"),
    ("pull", "dir", "l"),
    ("cover", "dir", "l"),
    ("split", "orient", "horz"),
    ("split", "dir", "out"),
    ("zoom", "dir", "out"),
    ("randomBar", "dir", "horz"),
    ("checker", "dir", "horz"),
    ("blinds", "dir", "horz"),
    ("comb", "dir", "horz"),
    ("wheel", "spokes", "4"),
    ("doors", "dir", "horz"),
    ("window", "dir", "horz"),
];

/// Whether two keys mean the same, whatever they leave out.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (Key::new(a), Key::new(b));
    let value = |k: &Key, s: &str| {
        let usual = USUAL.iter().find(|u| u.0 == k.name && u.1 == s);
        let left_out = match s {
            "dir" => usual.map_or("l", |u| u.2),
            _ => usual.map_or("0", |u| u.2),
        };
        k.get(s).unwrap_or(left_out).to_string()
    };
    let all = [
        "dir",
        "orient",
        "thruBlk",
        "spokes",
        "pattern",
        "prst",
        "invX",
        "isContent",
        "isInverted",
        "hasBounce",
        "option",
    ];
    // Some have a setting without a name for what it is when left out.
    let bare = |k: &Key| k.get("dir").is_none();
    let special = matches!(a.name, "ripple" | "warp" | "shred" | "flythrough");
    a.name == b.name
        && (!special || bare(&a) == bare(&b))
        && all.iter().all(|s| value(&a, s) == value(&b, s))
}

/// The transition as a key; `None` for no transition.
pub fn key_of(kind: &TransitionKind) -> Option<String> {
    let dir = |d: &MoveDirection| match d {
        MoveDirection::Left => "l",
        MoveDirection::Right => "r",
        MoveDirection::Up => "u",
        MoveDirection::Down => "d",
    };
    Some(match kind {
        TransitionKind::None => return None,
        TransitionKind::Fade {
            through_black: true,
        } => "fade thruBlk=1".into(),
        TransitionKind::Fade { .. } => "fade".into(),
        TransitionKind::Push(d) => format!("push dir={}", dir(d)),
        TransitionKind::Wipe(d) => format!("wipe dir={}", dir(d)),
        TransitionKind::Other { name, .. } => name.clone(),
    })
}

/// The transition a key stands for.
pub fn kind_of(key: &str) -> TransitionKind {
    let k = Key::new(key);
    let dir = match k.get("dir") {
        Some("r") => MoveDirection::Right,
        Some("u") => MoveDirection::Up,
        Some("d") => MoveDirection::Down,
        _ => MoveDirection::Left,
    };
    match k.name {
        "fade" => TransitionKind::Fade {
            through_black: k.get("thruBlk") == Some("1"),
        },
        "push" => TransitionKind::Push(dir),
        "wipe" => TransitionKind::Wipe(dir),
        _ => TransitionKind::Other {
            name: key.to_string(),
            raw: "".into(),
        },
    }
}

/// Where a transition is in [`OFFERED`], and which of its options it has.
pub fn place_of(kind: &TransitionKind) -> Option<(usize, usize)> {
    let key = key_of(kind)?;
    OFFERED.iter().enumerate().find_map(|(i, o)| {
        let option = o.options.iter().position(|x| same(x.1, &key))?;
        Some((i, option))
    })
}
