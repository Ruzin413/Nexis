//! Colors of a recipe: names with changes, and how well letters stand out.

use super::recipe::ColorSet;
use crate::design::Colors;

pub(super) type Rgb = [f64; 3];
/// The 12 colors of a theme.
pub(super) type Set = [Rgb; 12];

const NAMES: [(&str, &str, usize); 20] = [
    ("text", "tx1", 0),
    ("back", "bg1", 1),
    ("text2", "tx2", 2),
    ("back2", "bg2", 3),
    ("tx1", "tx1", 0),
    ("bg1", "bg1", 1),
    ("tx2", "tx2", 2),
    ("bg2", "bg2", 3),
    ("dk1", "tx1", 0),
    ("lt1", "bg1", 1),
    ("dk2", "tx2", 2),
    ("lt2", "bg2", 3),
    ("accent1", "accent1", 4),
    ("accent2", "accent2", 5),
    ("accent3", "accent3", 6),
    ("accent4", "accent4", 7),
    ("accent5", "accent5", 8),
    ("accent6", "accent6", 9),
    ("hlink", "hlink", 10),
    ("folHlink", "folHlink", 11),
];

/// A color of the theme, lighter, darker or see-through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spec {
    name: &'static str,
    slot: usize,
    light: u32,
    dark: u32,
    /// Percent.
    pub alpha: u32,
}

impl Spec {
    pub fn parse(text: &str) -> Option<Spec> {
        let end = text.find(['~', '!', '@']).unwrap_or(text.len());
        let (_, name, slot) = NAMES.iter().find(|n| n.0 == &text[..end])?;
        let part = |sign: char| {
            let from = text.find(sign)? + 1;
            let digits = text[from..].chars().take_while(char::is_ascii_digit);
            digits.collect::<String>().parse::<u32>().ok()
        };
        Some(Spec {
            name,
            slot: *slot,
            light: part('~').unwrap_or(0).min(100),
            dark: part('!').unwrap_or(0).min(100),
            alpha: part('@').unwrap_or(100).min(100),
        })
    }

    pub fn see_through(self, alpha: u32) -> Spec {
        Spec { alpha, ..self }
    }

    pub fn xml(self) -> String {
        let mut inside = String::new();
        if self.light > 0 {
            let l = self.light;
            inside += &format!(
                r#"<a:lumMod val="{}"/><a:lumOff val="{}"/>"#,
                (100 - l) * 1000,
                l * 1000
            );
        }
        if self.dark > 0 {
            inside += &format!(r#"<a:lumMod val="{}"/>"#, (100 - self.dark) * 1000);
        }
        if self.alpha < 100 {
            inside += &format!(r#"<a:alpha val="{}"/>"#, self.alpha * 1000);
        }
        match inside.is_empty() {
            true => format!(r#"<a:schemeClr val="{}"/>"#, self.name),
            false => format!(r#"<a:schemeClr val="{}">{inside}</a:schemeClr>"#, self.name),
        }
    }

    /// As shown, were it not see-through.
    pub fn rgb(self, set: &Set) -> Rgb {
        let c = set[self.slot];
        if self.light == 0 && self.dark == 0 {
            return c;
        }
        let (h, mut l, s) = to_hls(c);
        if self.light > 0 {
            let k = f64::from(self.light) / 100.0;
            l = l * (1.0 - k) + k;
        }
        l *= 1.0 - f64::from(self.dark) / 100.0;
        from_hls(h, l.clamp(0.0, 1.0), s)
    }
}

/// A color by its name; the first accent for one nobody knows.
pub(super) fn c(name: &str) -> Spec {
    Spec::parse(name).unwrap_or(Spec {
        name: "accent1",
        slot: 4,
        light: 0,
        dark: 0,
        alpha: 100,
    })
}

pub(super) fn over(top: Rgb, alpha: f64, below: Rgb) -> Rgb {
    std::array::from_fn(|i| top[i] * alpha + below[i] * (1.0 - alpha))
}

pub(super) fn contrast(a: Rgb, b: Rgb) -> f64 {
    let light = |c: Rgb| {
        let p = c.map(|v| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

pub(super) fn to_hls(c: Rgb) -> (f64, f64, f64) {
    let most = c.iter().copied().fold(f64::MIN, f64::max);
    let least = c.iter().copied().fold(f64::MAX, f64::min);
    let l = (most + least) / 2.0;
    let d = most - least;
    if d < 1e-9 {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 {
        d / (most + least)
    } else {
        d / (2.0 - most - least)
    };
    let [r, g, b] = c.map(|v| (most - v) / d);
    let h = if c[0] == most {
        b - g
    } else if c[1] == most {
        2.0 + r - b
    } else {
        4.0 + g - r
    };
    ((h / 6.0).rem_euclid(1.0), l, s)
}

pub(super) fn from_hls(h: f64, l: f64, s: f64) -> Rgb {
    if s == 0.0 {
        return [l; 3];
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let m1 = 2.0 * l - m2;
    let part = |h: f64| {
        let h = h.rem_euclid(1.0);
        if h < 1.0 / 6.0 {
            m1 + (m2 - m1) * h * 6.0
        } else if h < 0.5 {
            m2
        } else if h < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - h) * 6.0
        } else {
            m1
        }
    };
    [part(h + 1.0 / 3.0), part(h), part(h - 1.0 / 3.0)]
}

pub(super) fn number(c: Rgb) -> u32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2])
}

pub(super) fn rgb(v: u32) -> Rgb {
    [16, 8, 0].map(|s| f64::from((v >> s) & 255) / 255.0)
}

fn hex(text: &str, or: u32) -> Rgb {
    let digits = text.trim().trim_start_matches('#');
    let v = (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok());
    rgb(v.flatten().unwrap_or(or))
}

/// `color`, lighter or darker until it stands out from all `others`.
pub(super) fn until(color: Rgb, others: &[Rgb], need: f64) -> Rgb {
    let worst = |c: Rgb| {
        others
            .iter()
            .map(|o| contrast(c, *o))
            .fold(f64::MAX, f64::min)
    };
    if worst(color) >= need {
        return color;
    }
    let (h, l, s) = to_hls(color);
    let mut best = color;
    let ways = if l > 0.5 {
        [0.01, -0.01]
    } else {
        [-0.01, 0.01]
    };
    for way in ways {
        let steps = (if way > 0.0 { 1.0 - l } else { l } / 0.01).ceil() as u32;
        for step in 1..=steps {
            let at = (l + way * f64::from(step)).clamp(0.0, 1.0);
            // As a file has it, in 256 steps.
            let c = rgb(number(from_hls(h, at, s)));
            if worst(c) >= need {
                return c;
            }
            if worst(c) > worst(best) {
                best = c;
            }
        }
    }
    best
}

fn mix(a: Rgb, b: Rgb, share: f64) -> Rgb {
    rgb(number(over(b, share, a)))
}

fn one(s: &ColorSet) -> Set {
    let back = hex(&s.back, 0xFFFFFF);
    let dark = contrast(back, [1.0; 3]) > contrast(back, [0.0; 3]);
    let text = until(
        hex(&s.text, if dark { 0xFFFFFF } else { 0x202020 }),
        &[back],
        7.0,
    );
    let mut back2 = hex(&s.back2, number(mix(back, text, 0.07)));
    for _ in 0..20 {
        if contrast(text, back2) >= 6.0 {
            break;
        }
        back2 = mix(back2, back, 0.2);
    }
    let text2 = hex(&s.text2, number(mix(text, back, 0.25)));
    let text2 = until(text2, &[back, back2], 4.5);
    let usual = [0x1F6FB2, 0xE08A1E, 0x2A9D8F, 0xD1495B, 0x7B61C9, 0x6C7A89];
    let accents: [Rgb; 6] = std::array::from_fn(|i| {
        let given = s.accents.get(i % s.accents.len().max(1));
        hex(given.map_or("", String::as_str), usual[i])
    });
    let link = until(accents[0], &[back, back2], 4.5);
    let [a, b, c, d, e, f] = accents;
    [
        text,
        back,
        text2,
        back2,
        a,
        b,
        c,
        d,
        e,
        f,
        link,
        mix(link, text, 0.4),
    ]
}

/// At most four sets of colors that can be read, at least one.
pub(super) fn clean(sets: &[ColorSet]) -> Vec<(String, Set)> {
    let usual = [ColorSet::default()];
    let sets = if sets.is_empty() { &usual[..] } else { sets };
    let mut out: Vec<(String, Set)> = sets
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, s)| {
            let name = match s.name.trim() {
                "" => format!("Colors {}", i + 1),
                name => name.to_owned(),
            };
            (name, one(s))
        })
        .collect();
    // On each accent the same letters, dark or light, have to be readable
    // in all sets, for a shape names them once.
    for a in 4..10 {
        let first = &out[0].1;
        let t = usize::from(contrast(first[a], first[1]) >= 3.0);
        for (_, set) in &mut out {
            set[a] = until(set[a], &[set[t]], 4.5);
        }
    }
    out
}

/// As the theme of a file has them.
pub(super) fn numbers(set: &Set) -> Colors {
    set.map(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_with_their_changes() {
        let s = Spec::parse("accent2~80@30").unwrap();
        assert_eq!(
            s.xml(),
            r#"<a:schemeClr val="accent2"><a:lumMod val="20000"/><a:lumOff val="80000"/><a:alpha val="30000"/></a:schemeClr>"#
        );
        assert_eq!(c("text").xml(), r#"<a:schemeClr val="tx1"/>"#);
        assert_eq!(c("nonsense"), c("accent1"));
        assert!(Spec::parse("").is_none());
    }

    #[test]
    fn lighter_and_darker_as_in_powerpoint() {
        let mut set = [[0.0; 3]; 12];
        // Office blue: "80 % lighter" is D9E2F3, "25 % darker" 2F5496.
        set[4] = rgb(0x4472C4);
        let near = |a: u32, b: u32| {
            let far = |s: u32| ((a >> s) & 255).abs_diff((b >> s) & 255);
            assert!(far(16).max(far(8)).max(far(0)) <= 2, "{a:06X} {b:06X}");
        };
        near(number(c("accent1~80").rgb(&set)), 0xDAE3F3);
        near(number(c("accent1!25").rgb(&set)), 0x2F5597);
    }

    #[test]
    fn bad_colors_become_readable_ones() {
        let bad = ColorSet {
            text: "777777".into(),
            back: "808080".into(),
            text2: "808080".into(),
            back2: "777777".into(),
            accents: vec!["808080".into(), "zzz".into()],
            ..ColorSet::default()
        };
        for (_, set) in clean(&[bad, ColorSet::default()]) {
            assert!(contrast(set[0], set[1]) >= 4.5, "{set:?}");
            assert!(contrast(set[2], set[1]) >= 4.4);
            for a in 4..10 {
                let best = contrast(set[a], set[0]).max(contrast(set[a], set[1]));
                assert!(best >= 4.4, "{a} {best}");
            }
        }
    }
}
