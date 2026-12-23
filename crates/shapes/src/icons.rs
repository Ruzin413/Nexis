//! Icons to put into a document, drawn with strokes: those of Lucide, see
//! `data/LICENSE-LUCIDE`. `data/pack_icons.py` makes `data/icons.bin`.

use crate::reader::Reader;
use ed_render::{PathCmd, Point, Rect};
use std::sync::LazyLock;

/// Icons are drawn for a square this wide, with lines of 2.
const SIZE: f32 = 24.0;

#[derive(Clone, Debug)]
pub struct Icon {
    /// The name in the set, such as `arrow-down-left`.
    pub name: &'static str,
    /// Its other names and what it can stand for, parted by commas.
    pub words: &'static str,
    /// Places in [`icon_groups`].
    pub groups: &'static [u8],
    data: &'static [u8],
}

/// What to draw for an icon.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct IconPaths {
    /// To be stroked, with round ends and corners.
    pub lines: Vec<PathCmd>,
    pub width: f32,
    /// To be filled, in the same colour.
    pub fills: Vec<PathCmd>,
}

struct Set {
    groups: Vec<&'static str>,
    icons: Vec<Icon>,
}

static SET: LazyLock<Set> = LazyLock::new(|| {
    let mut r = Reader(include_bytes!("../data/icons.bin"));
    Set {
        groups: r.list(Reader::text),
        icons: r.list(|r| Icon {
            name: r.text(),
            words: r.text(),
            groups: r.block(),
            data: r.block(),
        }),
    }
});

/// All icons in alphabetical order.
pub fn icons() -> &'static [Icon] {
    &SET.icons
}

/// The names of the groups, in alphabetical order.
pub fn icon_groups() -> &'static [&'static str] {
    &SET.groups
}

/// The icon that is called so.
pub fn icon(name: &str) -> Option<&'static Icon> {
    let all = icons();
    let i = all.binary_search_by(|i| i.name.cmp(name)).ok()?;
    Some(&all[i])
}

/// The icons that have all words of `text` in their names or meanings, the
/// best first. A word may be only the start of one.
pub fn find_icons(text: &str) -> Vec<&'static Icon> {
    let text = text.to_lowercase();
    let wanted: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.is_empty() {
        return icons().iter().collect();
    }
    // Signs of computers, which come after things of the same name.
    const SIGNS: [&str; 5] = [
        "Coding & development",
        "Cursors",
        "File icons",
        "Layout",
        "Text formatting",
    ];
    let groups = icon_groups();
    let sign = |i: &Icon| {
        i.groups.iter().any(|g| {
            groups
                .get(usize::from(*g))
                .is_some_and(|g| SIGNS.contains(g))
        })
    };
    let mut found: Vec<(usize, &Icon)> = icons()
        .iter()
        .filter_map(|i| {
            let worst = wanted.iter().map(|w| i.rank(w)).sum::<Option<usize>>()?;
            // Of two that fit alike the plainer one is meant.
            let last = if sign(i) { 50 } else { 0 };
            Some((worst * 100 + last + i.name.split('-').count(), i))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, i)| i).collect()
}

impl Icon {
    /// The name for people: "Arrow down left".
    pub fn label(&self) -> String {
        let mut out = self.name.replace('-', " ");
        if let Some(first) = out.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        out
    }

    /// How well a word fits, 0 best.
    fn rank(&self, word: &str) -> Option<usize> {
        let parts = |s: &'static str, by: &'static [char]| s.split(by);
        if self.name.split('-').next() == Some(word) {
            // A tree of pines before one of folders.
            Some(0)
        } else if parts(self.name, &['-']).any(|p| p == word) {
            Some(1)
        } else if parts(self.words, &[' ', ',']).any(|p| p == word) {
            Some(2)
        } else if parts(self.name, &['-']).any(|p| p.starts_with(word)) {
            Some(3)
        } else if parts(self.words, &[' ', ',']).any(|p| p.starts_with(word)) {
            Some(4)
        } else {
            None
        }
    }

    /// The icon in the largest square in the middle of `frame`.
    pub fn paths(&self, frame: Rect) -> IconPaths {
        let scale = frame.w.min(frame.h) / SIZE;
        let left = frame.x + (frame.w - SIZE * scale) / 2.0;
        let top = frame.y + (frame.h - SIZE * scale) / 2.0;
        let mut r = Reader(self.data);
        let mut path = || {
            let (mut x, mut y) = (0, 0);
            let mut start = (0, 0);
            r.list(|r| {
                let mut next = |r: &mut Reader| {
                    x += r.signed();
                    y += r.signed();
                    let at = |v: i64, from: f32| from + v as f32 / 1000.0 * scale;
                    Point::new(at(x, left), at(y, top))
                };
                match r.byte() {
                    0 => {
                        let p = next(r);
                        start = (x, y);
                        PathCmd::MoveTo(p)
                    }
                    1 => PathCmd::LineTo(next(r)),
                    2 => PathCmd::CubicTo(next(r), next(r), next(r)),
                    _ => {
                        (x, y) = start;
                        PathCmd::Close
                    }
                }
            })
        };
        IconPaths {
            lines: path(),
            fills: path(),
            width: 2.0 * scale,
        }
    }

    /// The icon as an SVG file in one colour (`#4472C4`), as Office stores
    /// its own icons next to a picture of them.
    pub fn svg(&self, color: &str) -> String {
        use std::fmt::Write;
        let paths = self.paths(Rect::new(0.0, 0.0, SIZE, SIZE));
        let data = |cmds: &[PathCmd]| {
            let mut out = String::new();
            for c in cmds {
                let _ = match c {
                    PathCmd::MoveTo(p) => write!(out, "M{} {}", p.x, p.y),
                    PathCmd::LineTo(p) => write!(out, "L{} {}", p.x, p.y),
                    PathCmd::QuadTo(a, p) => write!(out, "Q{} {} {} {}", a.x, a.y, p.x, p.y),
                    PathCmd::CubicTo(a, b, p) => {
                        write!(out, "C{} {} {} {} {} {}", a.x, a.y, b.x, b.y, p.x, p.y)
                    }
                    PathCmd::Close => write!(out, "Z"),
                };
            }
            out
        };
        let mut out = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 24 24">"#,
        );
        if !paths.lines.is_empty() {
            let _ = write!(
                out,
                r#"<path d="{}" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
                data(&paths.lines)
            );
        }
        if !paths.fills.is_empty() {
            let _ = write!(out, r#"<path d="{}" fill="{color}"/>"#, data(&paths.fills));
        }
        out + "</svg>"
    }
}
