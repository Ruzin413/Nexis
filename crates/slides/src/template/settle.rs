//! A recipe somebody wrote without seeing it, such as a chat model, made
//! sound: from a background and a color or two come all the others, each
//! with enough contrast; colors that belong to no theme become the nearest
//! one that does; pages with contents have a calm background.

use super::colors::{Rgb, Set, clean, contrast, from_hls, number, rgb, to_hls, until};
use super::recipe::{Back, ColorSet, Place, Recipe};

/// Above this a background is not dark (the L of HSL).
const DARK: f64 = 0.2;
/// Of each accent with the backgrounds: enough for letters.
const ENOUGH: f64 = 4.5;
const THEME: [&str; 10] = [
    "back", "back2", "text", "text2", "accent1", "accent2", "accent3", "accent4", "accent5",
    "accent6",
];

fn read(text: &str) -> Option<Rgb> {
    let digits = text.trim().trim_start_matches('#');
    let fits = digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit());
    fits.then(|| u32::from_str_radix(digits, 16).ok())?.map(rgb)
}

fn write(c: Rgb) -> String {
    format!("{:06X}", number(c))
}

/// Six accents from those that were given: their neighbours, lighter and
/// darker.
fn six(given: Vec<Rgb>) -> [Rgb; 6] {
    let first = given.first().copied().unwrap_or(rgb(0x1F6FB2));
    let second = given.get(1).copied().unwrap_or_else(|| {
        let (h, l, s) = to_hls(first);
        from_hls(h + 0.42, l, s * 0.9)
    });
    std::array::from_fn(|i| {
        given.get(i).copied().unwrap_or_else(|| {
            let (h, l, s) = to_hls([first, second][i % 2]);
            let turn = [0.0, 0.0, 0.08, 0.08, -0.08, -0.06][i];
            from_hls(h + turn, l, s * 0.8)
        })
    })
}

/// All colors of a set, from its background and whatever else is there.
/// `dark` when the background has to be.
pub fn readable(s: &ColorSet, dark: bool) -> ColorSet {
    let text = read(&s.text);
    let light_text = text.is_some_and(|t| to_hls(t).1 > 0.6);
    let given: Vec<Rgb> = s.accents.iter().filter_map(|a| read(a)).collect();
    let mut back = read(&s.back).unwrap_or_else(|| match (dark || light_text, given.first()) {
        (false, _) => [1.0; 3],
        (true, hue) => {
            let (h, _, s) = to_hls(hue.copied().unwrap_or([0.5; 3]));
            from_hls(h, 0.09, s.min(0.45))
        }
    });
    let (h, l, sat) = to_hls(back);
    if dark && l > DARK {
        back = from_hls(h, 0.1, sat.min(0.6));
    }
    // On a middle color neither dark nor light letters are easy to read.
    let (h, l, sat) = to_hls(back);
    if contrast(back, [0.0; 3]).max(contrast(back, [1.0; 3])) < 9.0 {
        back = from_hls(h, if l < 0.5 { 0.16 } else { 0.9 }, sat);
    }
    let with = |v: Option<Rgb>| v.map(write).unwrap_or_default();
    let away = |v: Option<Rgb>, need: f64| v.filter(|c| contrast(*c, back) >= need);
    // Boxes stand off the page a little, not like another page.
    let box_ = read(&s.back2).filter(|c| contrast(*c, back) < 2.0);
    let sound = ColorSet {
        name: s.name.clone(),
        text: with(away(text, 3.0)),
        back: write(back),
        text2: with(away(read(&s.text2), 2.0)),
        back2: with(box_),
        accents: Vec::new(),
        given: s.given.clone(),
    };
    let set: Set = clean(&[sound.clone()])[0].1;
    let behind = [set[1], set[3]];
    let accents = six(given).map(|a| write(until(a, &behind, ENOUGH)));
    ColorSet {
        text: write(set[0]),
        back: write(set[1]),
        text2: write(set[2]),
        back2: write(set[3]),
        accents: accents.to_vec(),
        ..sound
    }
}

/// Whether the background of a set is dark.
pub fn is_dark(s: &ColorSet) -> bool {
    read(&s.back).is_some_and(|c| to_hls(c).1 <= DARK)
}

/// The name in the theme that shows most like `color`.
fn nearest(color: Rgb, set: &Set, names: &[&str]) -> String {
    let far = |c: Rgb| (0..3).map(|i| (c[i] - color[i]).powi(2)).sum::<f64>();
    let changes = std::iter::once(String::new())
        .chain((1..10).map(|n| format!("~{}", n * 10)))
        .chain((1..7).map(|n| format!("!{}", n * 10)));
    let changes: Vec<String> = changes.collect();
    let mut best = (f64::MAX, String::new());
    for name in names {
        for (i, change) in changes.iter().enumerate() {
            let all = format!("{name}{change}");
            let Some(spec) = super::colors::Spec::parse(&all) else {
                continue;
            };
            // Of two that are nearly alike the plain one.
            let away = far(spec.rgb(set)) + if i == 0 { 0.0 } else { 0.002 };
            if away < best.0 {
                best = (away, all);
            }
        }
    }
    best.1
}

/// The name of a color of the theme, whatever was written.
fn named(text: &str, set: &Set, usual: &str) -> String {
    let text = text.trim();
    if super::colors::Spec::parse(text).is_some() {
        return text.to_owned();
    }
    // What stands behind a color, such as @30, stays.
    let end = text.find(['~', '!', '@']).unwrap_or(text.len());
    match read(&text[..end]) {
        Some(c) => {
            let see = text.find('@').map_or("", |i| &text[i..]);
            nearest(c, set, &THEME) + see
        }
        None => usual.to_owned(),
    }
}

/// A calm background for pages with contents: the first or second one of
/// the theme, a little lighter or darker.
fn calm(text: &str, set: &Set) -> String {
    let name = named(text, set, "back");
    let quiet = name.starts_with("back");
    let light = name.split('~').nth(1).and_then(|n| n.parse::<u32>().ok());
    match quiet && light.unwrap_or(0) <= 20 {
        true => name,
        false => "back".into(),
    }
}

/// The accent of the theme so much lighter or darker that it shows as it was
/// meant: the theme has it with enough contrast for letters.
fn as_given(text: &str, meant: &Set, now: &Set) -> String {
    let Some(spec) = super::colors::Spec::parse(text) else {
        return text.to_owned();
    };
    let end = text.find(['~', '!', '@']).unwrap_or(text.len());
    let name = &text[..end];
    if !name.starts_with("accent") || spec.rgb(meant) == spec.rgb(now) {
        return text.to_owned();
    }
    let (_, want, _) = to_hls(spec.rgb(meant));
    let (_, l, _) = to_hls(super::colors::c(name).rgb(now));
    let (sign, part) = match want > l {
        true => ('~', (want - l) / (1.0 - l).max(0.01)),
        false => ('!', (l - want) / l.max(0.01)),
    };
    let part = (part * 100.0).round() as u32;
    let see = text.find('@').map_or("", |i| &text[i..]);
    match part {
        0 => format!("{name}{see}"),
        part => format!("{name}{sign}{part}{see}"),
    }
}

/// Text often stands on a glow, which is there to be faint.
const GLOW: u32 = 25;

fn faint(color: &mut String) {
    if let Some((plain, see)) = color.split_once('@')
        && see.parse::<u32>().is_ok_and(|n| n > GLOW)
    {
        *color = format!("{plain}@{GLOW}");
    }
}

/// Whether the accents of a set are what its given ones became.
fn comes_from(s: &ColorSet, dark: bool) -> bool {
    let given = ColorSet {
        accents: s.given.clone(),
        given: Vec::new(),
        ..s.clone()
    };
    let set = clean(&[readable(&given, dark)])[0].1;
    let accents = set[4..10].iter().map(|a| write(*a));
    accents.eq(s.accents.iter().cloned())
}

/// Makes a recipe sound. `dark`: its background has to be.
pub fn settle(recipe: &mut Recipe, dark: bool) {
    if dark && let Some(i) = recipe.colors.iter().position(is_dark) {
        recipe.colors.swap(0, i);
    }
    if recipe.colors.is_empty() {
        recipe.colors.push(ColorSet::default());
    }
    // As they were meant, before they are moved apart.
    let mut meant: Set = clean(&recipe.colors[..1])[0].1;
    let first = &recipe.colors[0];
    let again = !first.given.is_empty() && comes_from(first, dark);
    let given = match again {
        true => first.given.clone(),
        false => first.accents.clone(),
    };
    let read_all: Vec<Rgb> = given.iter().filter_map(|a| read(a)).collect();
    if !read_all.is_empty() {
        meant[4..10].copy_from_slice(&six(read_all));
    }
    for (i, s) in recipe.colors.iter_mut().enumerate() {
        *s = readable(s, dark && i == 0);
    }
    // Letters, lines and charts need the contrast. What is large and what is
    // only there to be looked at keeps the color as it was given.
    let now: Set = clean(&recipe.colors[..1])[0].1;
    recipe.colors[0].accents = now[4..10].iter().map(|a| write(*a)).collect();
    recipe.colors[0].given = given;
    // A shade in a recipe that was settled before is one from then.
    let bright = |text: &str| match again && text.contains(['~', '!']) {
        true => text.to_owned(),
        false => as_given(text, &meant, &now),
    };
    for (page, back) in &mut recipe.back {
        let strong = matches!(page.as_str(), "title" | "section" | "closing" | "quote");
        let one = |c: &str| match strong {
            true => bright(&named(c, &meant, "back")),
            false => calm(c, &meant),
        };
        match back {
            Back::One(c) => *c = one(c),
            Back::Two { from, to, .. } => (*from, *to) = (one(from), one(to)),
        }
    }
    let fix = |c: &mut String, usual: &str| {
        if !c.is_empty() {
            *c = named(c, &meant, usual);
        }
    };
    for d in &mut recipe.decor {
        // Colors under another name.
        let known = |n: &String| super::colors::Spec::parse(n).is_some();
        if d.colors.is_empty() && !d.names.is_empty() && d.names.iter().all(known) {
            d.colors = std::mem::take(&mut d.names);
        }
        if d.color.is_empty() && d.colors.is_empty() && d.gradient.is_none() {
            let usual = super::decor::usual(&d.kind);
            if usual.iter().any(|c| bright(c) != *c) {
                d.colors = usual.iter().map(|c| c.to_string()).collect();
            }
        }
        fix(&mut d.color, "accent1");
        if !d.color.is_empty() {
            d.color = bright(&d.color);
        }
        if d.kind == "glow" {
            faint(&mut d.color);
            d.strength = d.strength.map(|s| s.min(f64::from(GLOW) / 100.0));
        }
        for c in &mut d.colors {
            fix(c, "accent1");
            *c = bright(c);
        }
        match &mut d.gradient {
            Some(Back::One(c)) => {
                fix(c, "accent1");
                *c = bright(c);
            }
            Some(Back::Two { from, to, .. }) => {
                fix(from, "accent1");
                fix(to, "accent2");
                (*from, *to) = (bright(from), bright(to));
            }
            None => {}
        }
    }
    // An ornament in the color of the page would not be there.
    let backs: Vec<(String, Rgb)> = recipe
        .back
        .iter()
        .filter_map(|(page, b)| match b {
            Back::One(c) => Some((page.clone(), super::colors::c(c).rgb(&now))),
            Back::Two { .. } => None,
        })
        .collect();
    for d in recipe.decor.iter_mut().filter(|d| d.colors.len() > 1) {
        let behind = backs.iter().filter(|(page, _)| d.on.contains(page));
        let behind: Vec<Rgb> = behind.map(|b| b.1).collect();
        let shows = |c: &String| {
            let c = super::colors::c(c).rgb(&now);
            behind.iter().all(|b| contrast(c, *b) >= 1.25)
        };
        if d.colors.iter().any(shows) {
            d.colors.retain(shows);
        }
    }
    let ink = |p: &mut Place| {
        if let Some(c) = &mut p.color {
            *c = named(c, &meant, "text");
        }
    };
    for page in recipe.pages.values_mut() {
        page.title.iter_mut().for_each(ink);
        page.texts.iter_mut().flatten().for_each(ink);
    }
    fix(&mut recipe.look.accent, "accent1");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: &str, b: &str) -> f64 {
        contrast(read(a).unwrap(), read(b).unwrap())
    }

    fn sound(s: &ColorSet) {
        for back in [&s.back, &s.back2] {
            assert!(apart(&s.text, back) >= 6.0, "{s:?}");
            assert!(apart(&s.text2, back) >= 4.4, "{s:?}");
            for a in &s.accents {
                assert!(apart(a, back) >= 4.3, "{a} on {back}: {s:?}");
            }
        }
        assert_eq!(s.accents.len(), 6);
    }

    #[test]
    fn a_background_and_a_color_are_enough() {
        let colors = [
            "FFFFFF", "0B1A22", "FFF9F0", "8A5A20", "808080", "2B0A15", "4FD8CC", "FFEE00",
        ];
        for back in colors {
            for accent in colors {
                let s = ColorSet {
                    back: back.into(),
                    accents: vec![accent.into()],
                    ..ColorSet::default()
                };
                sound(&readable(&s, false));
                let dark = readable(&s, true);
                sound(&dark);
                assert!(is_dark(&dark), "{dark:?}");
            }
        }
        // Nothing at all, and nonsense.
        sound(&readable(&ColorSet::default(), false));
        let odd = ColorSet {
            text: "red".into(),
            back: "#12345".into(),
            accents: vec!["".into(), "blue".into()],
            ..ColorSet::default()
        };
        sound(&readable(&odd, false));
    }

    /// The talk about the monsoon: a dark set, and real colors behind the
    /// pages, which came out turquoise.
    #[test]
    fn real_colors_become_those_of_the_theme() {
        let mut r = Recipe {
            colors: vec![ColorSet {
                text: "E8F1F2".into(),
                back: "0B1A22".into(),
                text2: "9FB6BE".into(),
                back2: "14303A".into(),
                accents: ["4FD8CC", "F0B455", "8FCB7A", "3E7B8C", "C97B5E", "A9C2C9"]
                    .map(String::from)
                    .to_vec(),
                ..ColorSet::default()
            }],
            ..Recipe::default()
        };
        let one = |c: &str| Back::One(c.into());
        r.back.insert("*".into(), one("0B1A22"));
        r.back.insert("title".into(), one("F0B455"));
        r.back.insert("content".into(), one("accent1"));
        r.back.insert(
            "closing".into(),
            Back::Two {
                from: "08161D".into(),
                to: "sky".into(),
                angle: 90.0,
            },
        );
        r.decor.push(super::super::Decor {
            kind: "rect".into(),
            color: "4FD8CC@30".into(),
            colors: vec!["text".into(), "FFFFFF".into()],
            ..Default::default()
        });
        r.decor.push(super::super::Decor {
            kind: "glow".into(),
            color: "accent3@45".into(),
            ..Default::default()
        });
        settle(&mut r, true);
        assert_eq!(r.decor[1].color, "accent3@25");
        assert_eq!(r.back["*"], one("back"));
        assert_eq!(r.back["title"], one("accent2"));
        assert_eq!(r.back["content"], one("back"));
        let Back::Two { from, to, .. } = &r.back["closing"] else {
            panic!()
        };
        assert!(from.starts_with("back") && to == "back", "{from} {to}");
        assert_eq!(r.decor[0].color, "accent1@30");
        assert_eq!(r.decor[0].colors[0], "text");
        sound(&r.colors[0]);
        assert_eq!(r.colors[0].back, "0B1A22");
        // What was readable stays as it was chosen.
        assert_eq!(r.colors[0].accents[0], "4FD8CC");
    }

    /// The marigolds of a template for Tihar came out olive: their yellow was
    /// made dark enough for letters on cream.
    #[test]
    fn ornaments_keep_the_color_that_was_given() {
        let mut r = Recipe {
            colors: vec![ColorSet {
                back: "FFF6E4".into(),
                accents: ["E8871E", "8E1526", "F5C531"].map(String::from).to_vec(),
                ..ColorSet::default()
            }],
            ..Recipe::default()
        };
        let garland = |names: &[&str]| super::super::Decor {
            kind: "garland".into(),
            names: names.iter().map(|n| n.to_string()).collect(),
            ..Default::default()
        };
        r.decor.push(garland(&["accent1", "accent3"]));
        r.decor.push(garland(&[]));
        r.back.insert("title".into(), Back::One("accent1".into()));
        settle(&mut r, false);
        sound(&r.colors[0]);
        let set: Set = clean(&r.colors[..1])[0].1;
        let near = |name: &str, want: &str| {
            let (a, b) = (super::super::colors::c(name).rgb(&set), read(want).unwrap());
            let far = (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
            assert!(far < 0.03, "{name}: {} for {want}", write(a));
        };
        near(&r.decor[0].colors[0], "E8871E");
        near(&r.decor[0].colors[1], "F5C531");
        assert!(r.decor[0].names.is_empty());
        near(&r.decor[1].colors[1], "F5C531");
        // The garland on the red page has no red.
        let mut red = r.clone();
        red.back.insert("title".into(), Back::One("accent2".into()));
        let mut on_title = garland(&["accent2", "accent3"]);
        on_title.on = vec!["title".into()];
        red.decor = vec![on_title];
        settle(&mut red, false);
        assert_eq!(red.decor[0].colors.len(), 1);
        near(&red.decor[0].colors[0], "F5C531");
        let Back::One(back) = &r.back["title"] else {
            panic!()
        };
        near(back, "E8871E");
        // Again, as for a later change: nothing moves.
        let once = r.clone();
        settle(&mut r, false);
        assert_eq!(r.colors, once.colors);
        near(&r.decor[1].colors[1], "F5C531");
        // New ornaments get the bright ones too, and other colors begin anew.
        r.decor = vec![garland(&["accent3"])];
        settle(&mut r, false);
        near(&r.decor[0].colors[0], "F5C531");
        r.colors[0].accents = vec!["1F6FB2".into()];
        settle(&mut r, false);
        assert_eq!(r.colors[0].given, ["1F6FB2"]);
    }
}
