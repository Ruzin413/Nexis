//! Text Effects: shadow, reflection, glow and outline of letters, each
//! chosen by a picture of itself.

use std::rc::Rc;

use ed_render::{PathCmd, Point};
use gpui::{
    AnyElement, Bounds, IntoElement, PathBuilder, Pixels, Styled, Window, canvas,
    linear_color_stop, linear_gradient, px,
};

use super::Shell;
use super::ribbon::{Button, Choices, Entry};
use super::word::{end_try, try_out};
use crate::actions::{DesignCommand, LetterCommand as L, WordCommand};
use crate::fancy_picker::{HIGH, Tile, WIDE, letter_a};

const COLUMNS: usize = 5;
/// How high the letter in a picture is.
const LETTER: f32 = 30.0;

const DIRECTIONS: [&str; 9] = [
    "Shadow to the Bottom Right",
    "Shadow to the Bottom",
    "Shadow to the Bottom Left",
    "Shadow to the Right",
    "Shadow on All Sides",
    "Shadow to the Left",
    "Shadow to the Top Right",
    "Shadow to the Top",
    "Shadow to the Top Left",
];
/// Where they fall in the pictures.
const FALLS: [(f32, f32); 9] = [
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (1.0, 0.0),
    (0.0, 0.0),
    (-1.0, 0.0),
    (1.0, -1.0),
    (0.0, -1.0),
    (-1.0, -1.0),
];
const MIRRORS: [&str; 9] = [
    "Short Reflection, Touching",
    "Half Reflection, Touching",
    "Full Reflection, Touching",
    "Short Reflection, a Little Lower",
    "Half Reflection, a Little Lower",
    "Full Reflection, a Little Lower",
    "Short Reflection, Lower",
    "Half Reflection, Lower",
    "Full Reflection, Lower",
];
/// Points.
const GLOWS: [u8; 4] = [5, 8, 11, 18];
/// The outlines, with their places in the colors of the theme.
const LINES: [(&str, usize); 9] = [
    ("Dark Text", 0),
    ("Light Text", 1),
    ("Second Dark Color", 2),
    ("Accent 1", 4),
    ("Accent 2", 5),
    ("Accent 3", 6),
    ("Accent 4", 7),
    ("Accent 5", 8),
    ("Accent 6", 9),
];

struct Part {
    path: Vec<PathCmd>,
    /// With opacity, at the top and at the bottom.
    colors: (u32, u32),
    line: Option<f32>,
}

fn picture(parts: Vec<Part>) -> AnyElement {
    let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
        for p in &parts {
            let b = match p.line {
                Some(w) => PathBuilder::stroke(px(w)),
                None => PathBuilder::fill(),
            };
            let Some(path) = crate::shape_picker::path(b, &p.path, bounds.origin) else {
                continue;
            };
            let (from, to) = (gpui::rgba(p.colors.0), gpui::rgba(p.colors.1));
            match from == to {
                true => window.paint_path(path, from),
                false => {
                    let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
                    window.paint_path(path, linear_gradient(180., from, to));
                }
            }
        }
    };
    canvas(|_, _, _| (), draw)
        .w(px(WIDE))
        .h(px(HIGH))
        .into_any_element()
}

fn seen(rgb: u32, alpha: u32) -> u32 {
    rgb << 8 | alpha
}

fn letter(dx: f32, dy: f32) -> Vec<PathCmd> {
    let at = Point::new(WIDE / 2.0 - 14.0 + dx, HIGH / 2.0 + LETTER / 2.0 + dy);
    letter_a(at, LETTER)
}

fn solid(path: Vec<PathCmd>, color: u32) -> Part {
    Part {
        path,
        colors: (color, color),
        line: None,
    }
}

fn shadow(i: usize, ink: u32) -> AnyElement {
    let (x, y) = FALLS[i];
    let soft = [(3.2, 0x50), (2.4, 0x40)].map(|(by, alpha)| match (x, y) {
        (0.0, 0.0) => Part {
            line: Some(by * 1.5),
            ..solid(letter(0.0, 0.0), seen(0, alpha))
        },
        _ => solid(letter(x * by, y * by), seen(0, alpha)),
    });
    let mut parts = Vec::from(soft);
    parts.push(solid(letter(0.0, 0.0), seen(ink, 0xFF)));
    picture(parts)
}

fn mirror(i: usize, ink: u32) -> AnyElement {
    let (size, low) = ([0.4, 0.6, 0.95][i % 3], [0.5, 3.0, 6.0][i / 3]);
    let up = -9.0;
    let foot = HIGH / 2.0 + LETTER / 2.0 + up;
    // Only as much of the letter as fits; the rest fades away.
    let mirrored = letter(0.0, up).into_iter().map(|c| {
        c.map(|p| {
            Point::new(
                p.x,
                foot + low + ((foot - p.y) * 0.6).min(LETTER * 0.6 * size),
            )
        })
    });
    picture(vec![
        Part {
            path: mirrored.collect(),
            colors: (seen(ink, 0x90), seen(ink, 0x04)),
            line: None,
        },
        solid(letter(0.0, up), seen(ink, 0xFF)),
    ])
}

fn glow(color: u32, size: u8, ink: u32) -> AnyElement {
    let wide = f32::from(size) * 0.9;
    let mut parts: Vec<Part> = [1.0, 0.7, 0.4]
        .map(|w| Part {
            line: Some(wide * w),
            ..solid(letter(0.0, 0.0), seen(color, 0x48))
        })
        .into();
    parts.push(solid(letter(0.0, 0.0), seen(ink, 0xFF)));
    picture(parts)
}

fn outline(color: u32, ink: u32) -> AnyElement {
    let line = Part {
        line: Some(1.6),
        ..solid(letter(0.0, 0.0), seen(color, 0xFF))
    };
    picture(vec![solid(letter(0.0, 0.0), seen(ink, 0xFF)), line])
}

fn act(l: L) -> WordCommand {
    WordCommand::Design(DesignCommand::Letters(l))
}

fn tile(
    name: impl Into<gpui::SharedString>,
    l: L,
    draw: impl Fn() -> AnyElement + 'static,
) -> Entry {
    Entry::new(name)
        .draw(draw)
        .tries(try_out(act(l)))
        .does(act(l))
}

/// The button in the Font group of the Home tab.
pub(super) fn button() -> Button {
    Button::new("text-effects", "sparkles", "Text Effects")
        .letters("FT")
        .help("A shadow, a reflection, a glow or an outline for the letters.")
        .drop(|shell, _| entries(shell))
}

fn entries(shell: &Shell) -> Choices {
    let theme = shell.word_ribbon.state.theme;
    let ink = shell.text_format().color.unwrap_or(theme[0]);
    let plain = move || picture(vec![solid(letter(0.0, 0.0), seen(ink, 0xFF))]);
    let mut all = vec![Entry::heading("Looks")];
    let looks = shell.word_ribbon.catalog.fancy.clone();
    all.extend(looks.iter().enumerate().map(|(i, p)| {
        let picture = Rc::new(Tile::style(p));
        tile(p.name, L::Look(i), move || {
            picture.picture().into_any_element()
        })
    }));
    all.push(Entry::heading("Shadow"));
    all.push(tile("No Shadow", L::Shadow(None), plain));
    all.extend(
        (0..DIRECTIONS.len())
            .map(|i| tile(DIRECTIONS[i], L::Shadow(Some(i)), move || shadow(i, ink))),
    );
    all.push(Entry::heading("Reflection"));
    all.push(tile("No Reflection", L::Reflection(None), plain));
    all.extend(
        (0..MIRRORS.len())
            .map(|i| tile(MIRRORS[i], L::Reflection(Some(i)), move || mirror(i, ink))),
    );
    all.push(Entry::heading("Outline"));
    all.push(tile("No Outline", L::Outline(None), plain));
    all.extend(LINES.map(|(name, place)| {
        let color = theme[place];
        tile(
            format!("Outline in {name}"),
            L::Outline(Some(place)),
            move || outline(color, ink),
        )
    }));
    all.push(Entry::heading("Glow"));
    all.push(tile("No Glow", L::Glow(None), plain));
    for size in GLOWS {
        all.extend((0..6).map(|i| {
            let color = theme[4 + i];
            let name = format!("Glow of {size} pt in Accent {}", i + 1);
            tile(name, L::Glow(Some((i, size))), move || {
                glow(color, size, ink)
            })
        }));
    }
    all.extend([
        Entry::line(),
        Entry::new("Options…").does(act(L::Ask)),
        Entry::new("Plain Letters").does(act(L::Plain)),
    ]);
    Choices::new(all).tiles(COLUMNS).leave(end_try())
}
