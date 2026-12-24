//! What a recipe can be given by somebody who chooses rather than draws:
//! sets of colors from one color or a picture, pairs of fonts, backgrounds.

use super::colors::{from_hls, number, rgb, to_hls};
use super::recipe::{Back, ColorSet, Fonts, Recipe};

/// Fonts that go together and that every Windows has: for titles, for text.
pub const FONT_PAIRS: [(&str, &str); 14] = [
    ("Segoe UI Semibold", "Segoe UI"),
    ("Segoe UI Light", "Segoe UI"),
    ("Segoe UI Black", "Segoe UI"),
    ("Georgia", "Calibri"),
    ("Georgia", "Segoe UI"),
    ("Palatino Linotype", "Calibri"),
    ("Constantia", "Candara"),
    ("Cambria", "Calibri"),
    ("Corbel", "Corbel"),
    ("Franklin Gothic Medium", "Segoe UI"),
    ("Trebuchet MS", "Candara"),
    ("Bahnschrift", "Segoe UI"),
    ("Arial Black", "Arial"),
    ("Ink Free", "Candara"),
];

fn hex(h: f64, l: f64, s: f64) -> String {
    let c = from_hls(h.rem_euclid(1.0), l.clamp(0.0, 1.0), s.clamp(0.0, 1.0));
    format!("{:06X}", number(c))
}

/// Four sets of colors around one color: calm, with a second color, on
/// paper, and dark. What cannot be read is set right when they are used.
pub fn colors_from(color: u32) -> Vec<ColorSet> {
    let (h, l, s) = to_hls(rgb(color & 0xFF_FFFF));
    // Gray stays gray.
    let tint = |part: f64| if s < 0.06 { s } else { part };
    let main = l.clamp(0.24, 0.52);
    let set = |name: &str, all: [String; 4], accents: Vec<String>| {
        let [text, back, text2, back2] = all;
        ColorSet {
            name: name.into(),
            text,
            back,
            text2,
            back2,
            accents,
            given: Vec::new(),
        }
    };
    let quiet = |second: String| {
        vec![
            hex(h, main, s),
            second,
            hex(h, 0.26, tint(0.22)),
            hex(h, 0.68, s * 0.6),
            hex(h, 0.88, tint(0.3)),
            hex(h, 0.52, tint(0.1)),
        ]
    };
    let light = |paper: String| {
        [
            hex(h, 0.13, tint(0.28)),
            paper,
            hex(h, 0.38, tint(0.14)),
            hex(h, 0.955, tint(0.3)),
        ]
    };
    // Across the circle of colors, but not garish.
    let other = h + 0.45;
    vec![
        set(
            "Calm",
            light("FFFFFF".into()),
            quiet(hex(h, 0.75, tint(0.14))),
        ),
        set(
            "Two colors",
            light("FFFFFF".into()),
            quiet(hex(other, 0.55, tint(0.75))),
        ),
        set(
            "Paper",
            [
                hex(h, 0.15, tint(0.3)),
                hex(0.11, 0.975, 0.5),
                hex(h, 0.38, tint(0.16)),
                hex(0.1, 0.93, 0.35),
            ],
            quiet(hex(0.1, 0.72, 0.25)),
        ),
        set(
            "Dark",
            [
                hex(h, 0.96, tint(0.3)),
                hex(h, 0.1, tint(0.35)),
                hex(h, 0.78, tint(0.18)),
                hex(h, 0.17, tint(0.3)),
            ],
            vec![
                hex(h, 0.7, s.min(0.85)),
                hex(h, 0.32, tint(0.18)),
                hex(h, 0.85, tint(0.2)),
                hex(h, 0.4, s * 0.7),
                hex(h, 0.26, tint(0.25)),
                hex(h, 0.6, tint(0.12)),
            ],
        ),
    ]
}

/// The color a picture is remembered by: the strongest of those it has much
/// of. `None` when it has only gray. Pixels are red, green, blue, alpha.
pub fn color_of_picture(pixels: impl Iterator<Item = [u8; 4]>) -> Option<u32> {
    // Colors that differ little count as one: 5 bits of each part.
    let mut all = std::collections::HashMap::<u16, (u32, [u64; 3])>::new();
    let mut seen = 0u64;
    for [r, g, b, a] in pixels {
        if a < 128 {
            continue;
        }
        seen += 1;
        let key = u16::from(r >> 4) << 8 | u16::from(g >> 4) << 4 | u16::from(b >> 4);
        let one = all.entry(key).or_default();
        one.0 += 1;
        for (sum, v) in one.1.iter_mut().zip([r, g, b]) {
            *sum += u64::from(v);
        }
    }
    let mean = |(n, sums): &(u32, [u64; 3])| {
        let part = |i: usize| (sums[i] / u64::from(*n).max(1)) as u32;
        part(0) << 16 | part(1) << 8 | part(2)
    };
    let worth = |c: &(u32, [u64; 3])| {
        let (_, l, s) = to_hls(rgb(mean(c)));
        // Neither nearly white nor nearly black.
        let fits = s > 0.22 && (0.15..0.88).contains(&l);
        if fits { f64::from(c.0) * s } else { 0.0 }
    };
    let best = all.values().max_by(|a, b| worth(a).total_cmp(&worth(b)))?;
    // A few dots do not make its color.
    (worth(best) > seen as f64 * 0.002).then(|| mean(best))
}

/// How the pages of a recipe are painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// As the design has it.
    AsItIs,
    /// The first background everywhere.
    Plain,
    /// The second, a little darker.
    Tinted,
    /// From the first to the second.
    Soft,
    /// The accent behind the title, new parts and the end.
    Accent,
}

impl Behind {
    pub const ALL: [(Behind, &str); 5] = [
        (Behind::AsItIs, "As in the design"),
        (Behind::Plain, "Plain"),
        (Behind::Tinted, "Tinted"),
        (Behind::Soft, "Soft gradient"),
        (Behind::Accent, "Color on title pages"),
    ];

    /// Gives it to a recipe; `from` is the design it began with.
    pub fn put_in(self, recipe: &mut Recipe, from: &Recipe) {
        let one = |c: &str| Back::One(c.into());
        let mut all = match self {
            Behind::AsItIs => {
                recipe.back = from.back.clone();
                return;
            }
            Behind::Tinted => vec![("*", one("back2"))],
            Behind::Soft => vec![(
                "*",
                Back::Two {
                    from: "back".into(),
                    to: "back2".into(),
                    angle: 60.0,
                },
            )],
            Behind::Plain | Behind::Accent => vec![("*", one("back"))],
        };
        if self == Behind::Accent {
            for page in ["title", "section", "closing"] {
                all.push((page, one("accent1")));
            }
        }
        recipe.back = all.into_iter().map(|(p, b)| (p.to_owned(), b)).collect();
    }
}

impl Recipe {
    /// Takes the ornaments of another design, with the places of titles,
    /// texts and pictures that go with them.
    pub fn decorate_as(&mut self, other: &Recipe) {
        self.decor = other.decor.clone();
        self.pages = other.pages.clone();
        self.back = other.back.clone();
        self.size = other.size;
        self.look.mark = other.look.mark.clone();
        self.look.align = other.look.align.clone();
        self.look.number = other.look.number;
        self.look.frame = other.look.frame.clone();
        // Slides on pages the other one does not have.
        let known = [
            "title", "section", "content", "two", "picture", "quote", "closing",
        ];
        for s in &mut self.slides {
            if !known.contains(&s.page.as_str()) && !self.pages.contains_key(&s.page) {
                s.page = "content".into();
            }
        }
    }

    /// Takes away all ornaments; what is written stays where it is.
    pub fn undecorate(&mut self) {
        self.decor.clear();
        self.back.clear();
    }

    pub fn set_fonts(&mut self, pair: usize) {
        if let Some((head, body)) = FONT_PAIRS.get(pair) {
            self.fonts = Fonts {
                head: (*head).into(),
                body: (*body).into(),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::{color_sets, make, ours};
    use proptest::prelude::*;

    #[test]
    fn a_color_leads_to_four_sets_of_its_own() {
        let sets = colors_from(0x0F766E);
        assert_eq!(sets.len(), 4);
        assert_eq!(sets[0].accents[0], "0F766E");
        let recipe = Recipe {
            colors: sets,
            ..Recipe::default()
        };
        let all = color_sets(&recipe);
        let light = |c: u32| (c >> 8 & 255) as i32;
        assert!(light(all[0].1[1]) > 240 && light(all[3].1[1]) < 60);
        // Teal stays green and blue in all of them.
        for (name, c) in &all {
            let (r, g) = (c[4] >> 16, c[4] >> 8 & 255);
            assert!(g > r + 30, "{name} {:06X}", c[4]);
        }
    }

    #[test]
    fn a_picture_is_remembered_by_its_strongest_color() {
        let red = [200u8, 30, 40, 255];
        let many = |c: [u8; 4], n: usize| std::iter::repeat_n(c, n);
        let picture = many([250, 250, 250, 255], 900)
            .chain(many(red, 80))
            .chain(many([20, 20, 20, 255], 400))
            .chain(many([0, 200, 0, 0], 5000));
        assert_eq!(color_of_picture(picture), Some(0xC81E28));
        assert_eq!(color_of_picture(many([120, 120, 121, 255], 50)), None);
        assert_eq!(color_of_picture(std::iter::empty()), None);
    }

    #[test]
    fn a_design_takes_the_ornaments_of_every_other() {
        let all = ours::all();
        for other in all {
            let mut recipe = all[1].recipe.clone();
            recipe.decorate_as(&other.recipe);
            let made = make(&recipe).unwrap();
            assert_eq!(made.pres.slide_ids().len(), recipe.slides.len());
            for (way, name) in Behind::ALL {
                let mut r = recipe.clone();
                way.put_in(&mut r, &other.recipe);
                assert!(make(&r).is_ok(), "{} {name}", other.id);
            }
            recipe.undecorate();
            assert!(make(&recipe).is_ok());
        }
    }

    proptest! {
        #[test]
        fn any_color_can_be_chosen(color in 0..0x100_0000u32) {
            let recipe = Recipe { colors: colors_from(color), ..Recipe::default() };
            prop_assert_eq!(color_sets(&recipe).len(), 4);
        }
    }

    #[test]
    fn soft_boxes_are_seen_on_a_tinted_page() {
        use super::super::{Block, Slide};
        let block = r#"{"kind":"cards","items":[{"head":"One"},{"head":"Two"}]}"#;
        let show: Block = serde_json::from_str(block).unwrap();
        let mut r = Recipe {
            slides: vec![Slide {
                show: Some(show),
                ..Slide::default()
            }],
            ..Recipe::default()
        };
        let from = r.clone();
        for way in [Behind::Plain, Behind::Tinted] {
            way.put_in(&mut r, &from);
            let pres = make(&r).unwrap().pres;
            let id = pres.slide_ids()[0];
            let page = crate::background_rgb(&pres, id);
            let boxes = pres.slide(id).unwrap().shapes.iter();
            let boxes: Vec<u32> = boxes
                .filter(|s| s.name.starts_with("Box"))
                .filter_map(|s| match s.fill.as_ref()? {
                    ed_model::slides::Fill::Solid(color) => Some(pres.rgb(id, color)),
                    _ => None,
                })
                .collect();
            assert_eq!(boxes.len(), 2);
            assert!(boxes.iter().all(|b| *b != page), "{way:?}");
        }
    }
}
