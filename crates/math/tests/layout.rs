//! The layout against what Word made of the same equations, and what must be
//! true of every one.

mod common;

use common::*;
use ed_math::*;
use ed_render::Point;

#[test]
fn a_fraction_lies_around_the_axis() {
    let Some(font) = cambria() else {
        return;
    };
    let l = laid(&font, &from_linear("a/b"), true);
    // From the PDF that Word made: the letters are 8.21 above and 8.95 below
    // each other's baseline to within a tenth.
    assert_eq!(l.rules.len(), 1);
    let ys: Vec<f32> = l.runs.iter().map(|r| r.origin.y).collect();
    assert!(ys[0] < 0.0 && ys[1] > 0.0, "{ys:?}");
    assert_eq!(l.runs[0].size, 12.0);
    let inline = laid(&font, &from_linear("a/b"), false);
    assert!(inline.runs[0].size < 9.0);
}

#[test]
fn every_place_has_a_caret() {
    let Some(font) = cambria() else {
        return;
    };
    for linear in [
        "x=(-b±√(b^2-4ac))/2a",
        "∑_(k=0)^n▒(■(a&b@c&d))",
        "\"शब्द\"+क/ख",
    ] {
        let row = from_linear(linear);
        let l = laid(&font, &row, true);
        let mut editor = Editor::new(row);
        editor.caret = Place::default();
        let mut count = 0;
        loop {
            let caret = l.caret(&editor.caret);
            let caret = caret.unwrap_or_else(|| panic!("{linear}: none at {:?}", editor.caret));
            // A click there comes back to the same place, or to the one of
            // another row at the same spot.
            let p = Point::new(caret.x, caret.y + caret.h * 0.7);
            let back = l.caret(&l.place_at(p)).unwrap();
            assert!(
                (back.x - caret.x).abs() < 6.0,
                "{linear}: {:?}",
                editor.caret
            );
            count += 1;
            if !editor.go_to(Move::Right, false) {
                break;
            }
        }
        assert!(count >= 6, "{linear}: {count}");
        while editor.go_to(Move::Left, false) {
            count -= 1;
        }
        assert_eq!(count, 1, "{linear}");
    }
}

#[test]
fn a_long_equation_breaks_before_an_operator() {
    let Some(font) = cambria() else {
        return;
    };
    let row = from_linear("a+b+c+d+e+f+g+h=i+j+k");
    let whole = laid(&font, &row, true);
    let settings = Settings {
        font: &font,
        id: ed_render::FontId(1),
        words: &Fixed,
        size: 12.0,
        display: true,
        width: Some(whole.width / 2.0),
    };
    let l = layout(&row, &settings);
    assert!(l.width <= whole.width / 2.0 + 0.01);
    assert!(l.descent > 12.0);
    assert!(
        l.caret(&Place {
            path: Vec::new(),
            at: length(&row)
        })
        .unwrap()
        .y > 5.0
    );
}

/// Writes the places of all glyphs for a comparison with Word's PDF.
#[test]
fn dump() {
    let (Ok(path), Some(font)) = (std::env::var("NX_MATH_DUMP"), cambria()) else {
        return;
    };
    let text = std::fs::read_to_string(&path).unwrap();
    let mut out = String::new();
    for linear in text.lines() {
        let l = laid(&font, &from_linear(linear), true);
        out += &format!("# {linear}\n");
        for r in &l.runs {
            for g in &r.glyphs {
                out += &format!("g {} {} {} {} ", g.id, r.origin.x + g.x, r.origin.y, r.size);
                for cmd in font.outline(g.id, r.size) {
                    use ed_render::PathCmd::*;
                    out += &match cmd {
                        MoveTo(p) => format!("M{},{} ", p.x, p.y),
                        LineTo(p) => format!("L{},{} ", p.x, p.y),
                        QuadTo(a, p) => format!("Q{},{},{},{} ", a.x, a.y, p.x, p.y),
                        CubicTo(a, b, p) => {
                            format!("C{},{},{},{},{},{} ", a.x, a.y, b.x, b.y, p.x, p.y)
                        }
                        Close => "Z ".to_string(),
                    };
                }
                out += "\n";
            }
        }
        for r in &l.rules {
            out += &format!("r {} {} {} {}\n", r.rect.x, r.rect.y, r.rect.w, r.rect.h);
        }
        out += &format!("b {} {} {}\n", l.width, l.ascent, l.descent);
    }
    std::fs::write(path.clone() + ".out", out).unwrap();
    // The markup of all, to be opened in Word.
    let look = r#"<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr>"#;
    let structures = STRUCTURES.iter().flat_map(|g| g.items);
    let ready = EQUATIONS.iter().chain(structures).map(|r| r.linear);
    let markup: Vec<String> = text
        .lines()
        .chain(ready)
        .map(|linear| write(&from_linear(linear), look))
        .collect();
    std::fs::write(path + ".omml", markup.join("\n")).unwrap();
}

/// `data/places.txt` has the glyphs of equations in a PDF that Word made:
/// letter, place from the left, place from the first baseline, size.
#[test]
fn glyphs_stand_where_word_has_them() {
    let Some(font) = cambria() else {
        return;
    };
    for line in include_str!("data/places.txt").lines() {
        let (linear, places) = line.split_once('\t').unwrap();
        let l = laid(&font, &from_linear(linear), true);
        let ours: Vec<[f32; 3]> = l
            .runs
            .iter()
            .flat_map(|r| {
                let at = |g: &ed_render::Glyph| [r.origin.x + g.x, r.origin.y, r.size];
                r.glyphs.iter().map(at)
            })
            .collect();
        let word: Vec<(&str, [f32; 3])> = places
            .split(' ')
            .map(|p| {
                let mut parts = p.split(':');
                let letter = parts.next().unwrap();
                (
                    letter,
                    [(); 3].map(|_| parts.next().unwrap().parse().unwrap()),
                )
            })
            .collect();
        assert_eq!(ours.len(), word.len(), "{linear}");
        let left = ours.iter().map(|g| g[0]).fold(f32::MAX, f32::min);
        // Word's first glyph is one on the baseline or, before a fraction, not:
        // the shift that suits it is one of ours.
        let far = |up: f32| {
            let miss = word.iter().map(|(letter, w)| {
                let d = ours.iter().map(|g| {
                    let size = if (g[2] - w[2]).abs() > 0.1 { 9.0 } else { 0.0 };
                    (g[0] - left - w[0]).abs() + (g[1] - up - w[1]).abs() + size
                });
                (d.fold(f32::MAX, f32::min), *letter)
            });
            miss.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
        };
        let best = ours.iter().map(|g| far(g[1]));
        let (miss, letter) = best.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        // A root and a bracket stand up to 0.6 higher.
        assert!(miss < 0.7, "{linear}: {letter} is {miss} off");
    }
}

#[test]
fn signs_after_a_mark_stand_below_each_other() {
    let Some(font) = cambria() else {
        return;
    };
    let l = laid(&font, &from_linear("█(a&=b+c@&=d)"), true);
    let equal = font.glyph('=').unwrap();
    let at: Vec<f32> = l
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| (g.id, r.origin.x + g.x)))
        .filter(|g| g.0 == equal)
        .map(|g| g.1)
        .collect();
    assert_eq!(at.len(), 2);
    assert!((at[0] - at[1]).abs() < 0.01, "{at:?}");
}
