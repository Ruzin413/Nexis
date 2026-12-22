//! Lines under text that are not plain.

use ed_model::doc::Underline;
use ed_render::{Color, Item, PathCmd, Point};

/// How the line under text is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderlineLook {
    #[default]
    Plain,
    Double,
    Thick,
    Dotted,
    Dashed,
    Wave,
    /// Not under the spaces between words.
    Words,
}

/// More pieces than this are in no line that can be read.
const MOST: usize = 4_000;

impl UnderlineLook {
    pub(super) fn of(line: &Underline) -> Self {
        match line {
            Underline::None | Underline::Single => Self::Plain,
            Underline::Words => Self::Words,
            Underline::Double => Self::Double,
            Underline::Thick => Self::Thick,
            Underline::Dotted => Self::Dotted,
            Underline::Dash => Self::Dashed,
            Underline::Wave => Self::Wave,
            // Names such as "dashLongHeavy" and "wavyDouble".
            Underline::Other(name) => {
                let name = name.to_ascii_lowercase();
                let has = |part| name.contains(part);
                match () {
                    () if has("wav") => Self::Wave,
                    // Dots and dashes in turn are nearer to dashes.
                    () if has("dash") => Self::Dashed,
                    () if has("dot") => Self::Dotted,
                    () => Self::Plain,
                }
            }
        }
    }

    /// The line from `x0` to `x1` at `y` under text whose plain line is
    /// `w` thick.
    pub(super) fn draw(self, (x0, x1): (f32, f32), y: f32, w: f32, color: Color) -> Vec<Item> {
        let line = |a: f32, b: f32, y: f32, width: f32| Item::Line {
            from: Point::new(a, y),
            to: Point::new(b, y),
            width,
            color,
        };
        let broken = |on: f32, off: f32| -> Vec<Item> {
            let count = ((x1 - x0) / (on + off)).ceil().max(1.0) as usize;
            // From the left edge of the page, so that the runs of a word
            // that is formatted in parts fit together.
            let first = (x0 / (on + off)).floor();
            (0..=count.min(MOST))
                .map(|i| (first + i as f32) * (on + off))
                .map(|a| (a.max(x0), (a + on).min(x1)))
                .filter(|(a, b)| b > a)
                .map(|(a, b)| line(a, b, y, w))
                .collect()
        };
        match self {
            Self::Plain | Self::Words => vec![line(x0, x1, y, w)],
            Self::Double => vec![line(x0, x1, y, w), line(x0, x1, y + 2.0 * w, w)],
            Self::Thick => vec![line(x0, x1, y + w * 0.5, 2.0 * w)],
            Self::Dotted => broken(w, w),
            Self::Dashed => broken(4.0 * w, 2.0 * w),
            Self::Wave => {
                let step = 2.0 * w;
                let up = |i: usize| y + if i.is_multiple_of(2) { w } else { -w };
                let first = (x0 / step).floor();
                let count = (((x1 - x0) / step).ceil().max(1.0) as usize).min(MOST);
                let mut cmds = vec![PathCmd::MoveTo(Point::new(x0, up(first as usize)))];
                cmds.extend((1..=count).map(|i| {
                    let x = (first + i as f32) * step;
                    PathCmd::LineTo(Point::new(x.clamp(x0, x1), up(first as usize + i)))
                }));
                vec![Item::Path {
                    cmds,
                    color,
                    stroke: Some(w * 0.8),
                }]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Color = Color(0xFF);

    fn ends(items: &[Item]) -> Vec<(f32, f32)> {
        let line = |i: &Item| match i {
            Item::Line { from, to, .. } => (from.x, to.x),
            _ => panic!("{i:?}"),
        };
        items.iter().map(line).collect()
    }

    #[test]
    fn broken_lines_stay_between_the_ends_and_meet_between_runs() {
        let draw = |a, b| ends(&UnderlineLook::Dashed.draw((a, b), 5.0, 1.0, INK));
        assert_eq!(draw(0.0, 12.0), [(0.0, 4.0), (6.0, 10.0)]);
        // Cut at 8, both halves together are the same line.
        assert_eq!(draw(0.0, 8.0), [(0.0, 4.0), (6.0, 8.0)]);
        assert_eq!(draw(8.0, 12.0), [(8.0, 10.0)]);
        let dots = UnderlineLook::Dotted.draw((0.0, 1e9), 5.0, 1.0, INK);
        assert!(dots.len() <= MOST + 1);
    }

    #[test]
    fn names_of_word_find_their_look() {
        let of = |n: &str| UnderlineLook::of(&Underline::Other(n.into()));
        assert_eq!(of("dashLongHeavy"), UnderlineLook::Dashed);
        assert_eq!(of("wavyDouble"), UnderlineLook::Wave);
        assert_eq!(of("dottedHeavy"), UnderlineLook::Dotted);
        assert_eq!(of("dotDash"), UnderlineLook::Dashed);
    }
}
