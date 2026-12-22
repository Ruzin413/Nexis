//! Puts an equation together after the rules of TeX (The TeXbook, appendix G)
//! with the distances of the font.

use ed_render::{FontId, Glyph, PathCmd, Point, Rect};

use crate::font::{C, Construction, Corner, MathFont, Metrics};
use crate::letters::{Class, class, space, styled};
use crate::tree::*;

/// What is nested deeper takes no room.
const MAX_DEPTH: usize = 200;
/// No sign is made of more parts.
const MAX_PARTS: usize = 2000;

/// Words in an equation, and letters that its font does not have, such as
/// those of Devanagari, are shaped by the fonts of the text.
pub trait Words {
    fn shape(&self, text: &str, size: f32, bold: bool, italic: bool) -> Shaped;
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shaped {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub glyphs: Vec<Glyph>,
    /// Where the caret can stand: the place in the text and how far right.
    pub stops: Vec<(usize, f32)>,
}

/// Leads from a row to one inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Step {
    /// The part of the row.
    pub node: usize,
    /// Which of the rows of that part, as [`Node::slots`] counts them.
    pub slot: usize,
}

/// An equation ready to draw. The origin is the left end of its baseline, y
/// goes down.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub runs: Vec<Run>,
    pub rules: Vec<Rule>,
    pub strokes: Vec<Stroke>,
    /// Rows with nothing in them yet, to be shown on the screen only.
    pub empty: Vec<Rect>,
    pub rows: Vec<RowBox>,
    /// The markup of the looks that `format` of the others counts from 1;
    /// 0 is the look of the paragraph.
    pub formats: Vec<Box<str>>,
}

/// Glyphs on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub origin: Point,
    pub size: f32,
    pub glyphs: Vec<Glyph>,
    pub format: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub rect: Rect,
    pub format: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub path: Vec<PathCmd>,
    pub width: f32,
    pub format: usize,
}

/// Where a row lies and where in it the caret can stand.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RowBox {
    pub path: Vec<Step>,
    pub rect: Rect,
    /// The size of its letters.
    pub size: f32,
    /// The places, as [`crate::edit::Place`] counts them, and where they are.
    pub stops: Vec<(usize, Point)>,
}

pub struct Settings<'a> {
    pub font: &'a MathFont,
    /// The number under which the caller draws that font.
    pub id: FontId,
    pub words: &'a dyn Words,
    pub size: f32,
    /// On a line of its own: larger sums and fractions.
    pub display: bool,
    /// Lines wider than this are broken before an operator.
    pub width: Option<f32>,
}

/// Lays out an equation.
pub fn layout(row: &Row, settings: &Settings) -> Layout {
    let mut l = Layouter {
        font: settings.font,
        id: settings.id,
        words: settings.words,
        size: settings.size,
        path: Vec::new(),
        rows: Vec::new(),
        formats: Vec::new(),
        format: 0,
    };
    let s = Style {
        level: u8::from(!settings.display),
        cramped: false,
        inline: !settings.display,
    };
    let made = match settings.width {
        Some(width) => l.broken(row, s, width),
        None => l.row(row, s),
    };
    l.finish(made)
}

#[derive(Clone, Copy)]
struct Style {
    /// 0 on a line of its own, 1 in text, 2 in scripts, 3 in their scripts.
    level: u8,
    /// Whether something is above it, so that raised parts stay lower.
    cramped: bool,
    /// Whether the equation stands in a line of text. There fractions are
    /// small; elsewhere they keep the size of the letters, as in Word.
    inline: bool,
}

impl Style {
    fn cramped(self) -> Style {
        Style {
            cramped: true,
            ..self
        }
    }

    fn script(self) -> Style {
        Style {
            level: if self.level < 2 { 2 } else { 3 },
            ..self
        }
    }

    /// In a fraction.
    fn part(self) -> Style {
        let level = match self.level {
            0 => 1,
            1 if !self.inline => 1,
            n => (n + 1).min(3),
        };
        Style { level, ..self }
    }

    fn cell(self) -> Style {
        Style {
            level: self.level.max(1),
            ..self
        }
    }
}

/// Something laid out around its origin on the baseline; y goes down.
#[derive(Default)]
struct Made {
    width: f32,
    ascent: f32,
    descent: f32,
    parts: Vec<(Point, Part)>,
    /// If it is one glyph only: which.
    single: Option<u32>,
    /// What it leans out to the right.
    italic: f32,
    /// Where the middle of an accent goes.
    accent: Option<f32>,
    /// The space before it, which goes away at the start of a line.
    lead: f32,
    classes: Option<(Class, Class)>,
}

enum Part {
    Glyph {
        glyph: u32,
        font: FontId,
        size: f32,
        format: usize,
    },
    Rule {
        w: f32,
        h: f32,
        format: usize,
    },
    Stroke {
        to: Vec<Point>,
        width: f32,
        format: usize,
    },
    Empty {
        w: f32,
        h: f32,
    },
    Stop {
        row: usize,
        at: usize,
    },
    Row {
        row: usize,
        w: f32,
        ascent: f32,
        descent: f32,
    },
}

impl Made {
    fn put(&mut self, x: f32, y: f32, other: Made) {
        let moved = other.parts.into_iter();
        self.parts
            .extend(moved.map(|(p, part)| (Point::new(p.x + x, p.y + y), part)));
    }

    fn rule(&mut self, r: Rect, format: usize) {
        let part = Part::Rule {
            w: r.w,
            h: r.h,
            format,
        };
        self.parts.push((Point::new(r.x, r.y), part));
    }

    fn height(&self) -> f32 {
        self.ascent + self.descent
    }

    fn left(&self) -> Class {
        self.classes.map_or(Class::Usual, |c| c.0)
    }

    fn right(&self) -> Class {
        self.classes.map_or(Class::Usual, |c| c.1)
    }

    fn with(mut self, left: Class, right: Class) -> Made {
        self.classes = Some((left, right));
        self
    }
}

/// Where a row is cut into pieces.
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Nowhere,
    /// At the signs `&`, which are not shown.
    Marks,
    /// Where a line may end.
    Breaks,
}

/// A piece of a row on its way: what it is and which places it holds.
struct Atom {
    made: Made,
    at: usize,
    /// The places inside it, counted from `at`, and how far right.
    stops: Vec<(usize, f32)>,
    slanted: bool,
    is_mark: bool,
}

struct Layouter<'a> {
    font: &'a MathFont,
    id: FontId,
    words: &'a dyn Words,
    size: f32,
    path: Vec<Step>,
    /// The path and the size of every row so far.
    rows: Vec<(Vec<Step>, f32)>,
    formats: Vec<Box<str>>,
    format: usize,
}

impl Layouter<'_> {
    fn em(&self, s: Style) -> f32 {
        let c = &self.font.constants;
        let scale = match s.level {
            0 | 1 => return self.size,
            2 => c.script_scale,
            _ => c.script_script_scale,
        };
        // Word has sizes of whole and half points.
        let size = self.size * scale;
        if size >= 4.0 {
            (size * 2.0).floor() / 2.0
        } else {
            size
        }
    }

    fn c(&self, s: Style, c: C) -> f32 {
        self.font.constants[c] * self.em(s)
    }

    fn finish(self, made: Made) -> Layout {
        let mut out = Layout {
            width: made.width,
            ascent: made.ascent,
            descent: made.descent,
            formats: self.formats,
            ..Layout::default()
        };
        let row = |(path, size): (Vec<Step>, f32)| RowBox {
            path,
            size,
            ..RowBox::default()
        };
        out.rows = self.rows.into_iter().map(row).collect();
        for (p, part) in made.parts {
            match part {
                Part::Glyph {
                    glyph,
                    font,
                    size,
                    format,
                } => {
                    let fits =
                        |r: &&mut Run| r.origin.y == p.y && r.size == size && r.format == format;
                    if let Some(run) = out.runs.last_mut().filter(fits) {
                        run.glyphs.push(Glyph {
                            font,
                            id: glyph,
                            x: p.x - run.origin.x,
                            y: 0.0,
                        });
                        continue;
                    }
                    let glyphs = vec![Glyph {
                        font,
                        id: glyph,
                        x: 0.0,
                        y: 0.0,
                    }];
                    out.runs.push(Run {
                        origin: p,
                        size,
                        glyphs,
                        format,
                    });
                }
                Part::Rule { w, h, format } => {
                    let rect = Rect::new(p.x, p.y, w, h);
                    out.rules.push(Rule { rect, format });
                }
                Part::Stroke { to, width, format } => {
                    let mut path = vec![PathCmd::MoveTo(p)];
                    let points = to.iter().map(|q| Point::new(p.x + q.x, p.y + q.y));
                    path.extend(points.map(PathCmd::LineTo));
                    out.strokes.push(Stroke {
                        path,
                        width,
                        format,
                    });
                }
                Part::Empty { w, h } => out.empty.push(Rect::new(p.x, p.y - h, w, h)),
                Part::Stop { row, at } => out.rows[row].stops.push((at, p)),
                Part::Row {
                    row,
                    w,
                    ascent,
                    descent,
                } => {
                    let rect = &mut out.rows[row].rect;
                    let (x, y) = (p.x, p.y - ascent);
                    let new = Rect::new(x, y, w, ascent + descent);
                    // A row on several lines has several.
                    *rect = if rect.h == 0.0 {
                        new
                    } else {
                        union(*rect, new)
                    };
                }
            }
        }
        out
    }

    /// The row in slot `slot` of part `node` of the row being laid out.
    fn slot(&mut self, node: usize, slot: usize, row: &Row, s: Style) -> Made {
        self.path.push(Step { node, slot });
        let made = self.row(row, s);
        self.path.pop();
        made
    }

    fn row(&mut self, row: &Row, s: Style) -> Made {
        self.pieces(row, s, Cut::Nowhere).pop().unwrap_or_default()
    }

    /// The whole equation on lines of at most this width where possible.
    fn broken(&mut self, row: &Row, s: Style, width: f32) -> Made {
        let pieces = self.pieces(row, s, Cut::Breaks);
        let mut lines: Vec<Made> = Vec::new();
        // The lines after the first are set in.
        let indent = 2.0 * self.em(s);
        for piece in pieces {
            match lines.last_mut() {
                Some(line) if line.width + piece.lead + piece.width <= width => append(line, piece),
                Some(_) => {
                    let mut line = Made {
                        width: indent,
                        ..Made::default()
                    };
                    append(&mut line, Made { lead: 0.0, ..piece });
                    lines.push(line);
                }
                None => lines.push(piece),
            }
        }
        if lines.len() == 1 {
            return lines.pop().unwrap_or_default();
        }
        let (gap, line) = self.line_distance(s);
        let mut out = Made::default();
        let mut y = 0.0;
        for (i, made) in lines.into_iter().enumerate() {
            if i == 0 {
                out.ascent = made.ascent;
            } else {
                y += (out.descent - y + made.ascent + gap).max(line);
            }
            out.width = out.width.max(made.width);
            out.descent = y + made.descent;
            out.put(0.0, y, made);
        }
        out
    }

    /// The least gap between lines, and the usual distance of baselines.
    fn line_distance(&self, s: Style) -> (f32, f32) {
        let em = self.em(s);
        (0.2 * em, 1.2 * em)
    }

    fn pieces(&mut self, row: &Row, s: Style, cut: Cut) -> Vec<Made> {
        let id = self.rows.len();
        let em = self.em(s);
        if self.path.len() > MAX_DEPTH {
            return vec![Made::default()];
        }
        self.rows.push((self.path.clone(), em));
        if row.is_empty() {
            let (w, h) = (0.5 * em, 0.66 * em);
            let edge = 0.06 * em;
            let mut out = Made {
                width: w + 2.0 * edge,
                ascent: h,
                ..Made::default()
            };
            out.parts
                .push((Point::new(edge, 0.0), Part::Empty { w, h }));
            out.parts
                .push((Point::new(edge, 0.0), Part::Stop { row: id, at: 0 }));
            let part = Part::Row {
                row: id,
                w: out.width,
                ascent: h,
                descent: 0.2 * em,
            };
            out.parts.push((Point::new(0.0, 0.0), part));
            return vec![out];
        }
        let mut atoms: Vec<Atom> = Vec::new();
        let mut at = 0;
        let outer = self.format;
        for (i, node) in row.iter().enumerate() {
            if let Some(format) = &node.format {
                let known = self.formats.iter().position(|f| f == format);
                let known = known.unwrap_or_else(|| {
                    self.formats.push(format.clone());
                    self.formats.len() - 1
                });
                self.format = known + 1;
            }
            match &node.kind {
                Kind::Text(t) => {
                    self.text(t, at, s, cut, &mut atoms);
                    at += t.text.len();
                }
                kind => {
                    let made = self.node(i, kind, s);
                    atoms.push(Atom {
                        made,
                        at,
                        stops: vec![(0, 0.0)],
                        slanted: false,
                        is_mark: false,
                    });
                    at += 1;
                }
            }
            self.format = outer;
        }
        operators(&mut atoms);
        let one = atoms.len() == 1 && !atoms[0].is_mark;
        let mut out = Vec::new();
        let mut piece = Made::default();
        let mut last: Option<Class> = None;
        for i in 0..atoms.len() {
            let next_slants = atoms.get(i + 1).is_some_and(|n| n.slanted);
            let atom = &mut atoms[i];
            let made = std::mem::take(&mut atom.made);
            if atom.is_mark {
                piece.parts.push((
                    Point::new(piece.width, 0.0),
                    Part::Stop {
                        row: id,
                        at: atom.at,
                    },
                ));
                out.push(std::mem::take(&mut piece));
                // The space before a sign is there on every line, also where
                // nothing stands before the mark.
                last = last.or(Some(Class::Usual));
                continue;
            }
            let (left, right) = (made.left(), made.right());
            let before = last.map_or(0.0, |class| {
                let (n, also) = space(class, left);
                if also || s.level < 2 {
                    n * em / 18.0
                } else {
                    0.0
                }
            });
            let may_break =
                matches!(left, Class::Binary | Class::Relation) && !piece.parts.is_empty();
            if cut == Cut::Breaks && may_break {
                out.push(std::mem::take(&mut piece));
                piece.lead = before;
            } else {
                piece.width += before;
            }
            for (n, x) in &atom.stops {
                let p = Point::new(piece.width + x, 0.0);
                piece.parts.push((
                    p,
                    Part::Stop {
                        row: id,
                        at: atom.at + n,
                    },
                ));
            }
            piece.ascent = piece.ascent.max(made.ascent);
            piece.descent = piece.descent.max(made.descent);
            if one {
                piece.single = made.single;
                piece.italic = made.italic;
                piece.accent = made.accent;
                piece.classes = made.classes;
            } else {
                let first = piece.classes.map_or(left, |c| c.0);
                piece.classes = Some((first, right));
            }
            let x = piece.width;
            piece.width += made.width;
            if !one && !next_slants {
                piece.width += made.italic;
            }
            piece.put(x, 0.0, made);
            last = Some(right);
        }
        piece
            .parts
            .push((Point::new(piece.width, 0.0), Part::Stop { row: id, at }));
        out.push(piece);
        for piece in &mut out {
            let part = Part::Row {
                row: id,
                w: piece.width,
                ascent: piece.ascent.max(0.66 * em),
                descent: piece.descent.max(0.2 * em),
            };
            piece.parts.push((Point::new(0.0, 0.0), part));
        }
        out
    }

    fn text(&mut self, t: &Text, start: usize, s: Style, cut: Cut, atoms: &mut Vec<Atom>) {
        if t.look.words {
            atoms.push(self.shaped(&t.text, start, t.look, s));
            return;
        }
        let em = self.em(s);
        let mut chars = t.text.char_indices().peekable();
        let mut before = None;
        while let Some((i, c)) = chars.next() {
            let at = start + i;
            let next = chars.peek().map(|(_, c)| *c);
            if c == '&' && cut == Cut::Marks {
                atoms.push(Atom {
                    made: Made::default(),
                    at,
                    stops: Vec::new(),
                    slanted: false,
                    is_mark: true,
                });
                before = Some(c);
                continue;
            }
            if let Some(w) = blank(c) {
                let width = match c {
                    ' ' | '\u{A0}' => self
                        .font
                        .glyph(' ')
                        .map_or(0.25, |g| self.font.metrics(g).advance),
                    _ => w,
                };
                let made = Made {
                    width: width * em,
                    ..Made::default()
                };
                atoms.push(Atom {
                    made,
                    at,
                    stops: vec![(0, 0.0)],
                    slanted: false,
                    is_mark: false,
                });
                before = Some(c);
                continue;
            }
            let shown = styled(usual_sign(c), t.look);
            let Some(glyph) = self.font.glyph(shown).or_else(|| self.font.glyph(c)) else {
                // All that follows and is not in the font either.
                let mut end = i + c.len_utf8();
                while let Some((j, c)) = chars.peek().copied() {
                    // The joiners of Devanagari belong to the letters.
                    let joins = matches!(c, '\u{200C}' | '\u{200D}');
                    if !joins && (blank(c).is_some() || self.font.glyph(c).is_some() || c == '&') {
                        break;
                    }
                    end = j + c.len_utf8();
                    chars.next();
                }
                atoms.push(self.shaped(&t.text[i..end], at, t.look, s));
                before = None;
                continue;
            };
            let glyph = match s.level {
                0 | 1 => glyph,
                n => self.font.small(glyph, usize::from(n) - 2),
            };
            let made = self.glyph(glyph, em);
            let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
            let class = match c {
                ',' if is_digit(before) && is_digit(next) => Class::Usual,
                _ => class(c),
            };
            let made = match class {
                Class::Large if s.level == 0 => self.large(glyph, s),
                _ => made,
            };
            let is_mark = matches!(c, '\u{300}'..='\u{36F}' | '\u{20D0}'..='\u{20FF}');
            atoms.push(Atom {
                made: made.with(class, class),
                at,
                stops: if is_mark { Vec::new() } else { vec![(0, 0.0)] },
                slanted: shown != c
                    && self.font.italic_correction(glyph) >= 0.0
                    && c.is_alphabetic(),
                is_mark: false,
            });
            before = Some(c);
        }
    }

    fn shaped(&self, text: &str, at: usize, look: Look, s: Style) -> Atom {
        use crate::tree::Style::*;
        let em = self.em(s);
        let bold = matches!(look.style, Some(Bold | BoldItalic));
        let italic = matches!(look.style, Some(Italic | BoldItalic));
        let shaped = self.words.shape(text, em, bold, italic);
        let mut made = Made {
            width: shaped.width,
            ascent: shaped.ascent,
            descent: shaped.descent,
            ..Made::default()
        };
        for g in shaped.glyphs {
            let part = Part::Glyph {
                glyph: g.id,
                font: g.font,
                size: em,
                format: self.format,
            };
            made.parts.push((Point::new(g.x, g.y), part));
        }
        let mut stops = shaped.stops;
        // The end belongs to what follows.
        stops.retain(|(n, _)| *n < text.len());
        if stops.first().is_none_or(|(n, _)| *n != 0) {
            stops.insert(0, (0, 0.0));
        }
        Atom {
            made,
            at,
            stops,
            slanted: false,
            is_mark: false,
        }
    }

    fn glyph(&self, glyph: u32, em: f32) -> Made {
        let m = self.font.metrics(glyph);
        let part = Part::Glyph {
            glyph,
            font: self.id,
            size: em,
            format: self.format,
        };
        Made {
            width: m.advance * em,
            ascent: m.ascent * em,
            descent: m.descent * em,
            parts: vec![(Point::new(0.0, 0.0), part)],
            single: Some(glyph),
            italic: self.font.italic_correction(glyph) * em,
            accent: Some(self.font.accent_at(glyph) * em),
            ..Made::default()
        }
    }

    /// A sum or the like for a line of its own, around the axis.
    fn large(&self, glyph: u32, s: Style) -> Made {
        let em = self.em(s);
        // Cambria Math asks for so little that an integral would stay small;
        // Word takes the next larger one.
        let least = self.font.constants.display_operator_min_height.max(1.36);
        let forms = self
            .font
            .taller(glyph)
            .map(|c| c.variants.as_slice())
            .unwrap_or_default();
        let found = forms
            .iter()
            .find(|(_, size)| *size >= least)
            .or(forms.last());
        let made = self.glyph(found.map_or(glyph, |(g, _)| *g), em);
        self.centred(made, s)
    }

    /// Moves it so that its middle is on the axis.
    fn centred(&self, made: Made, s: Style) -> Made {
        let axis = self.c(s, C::Axis);
        let up = axis - (made.ascent - made.descent) / 2.0;
        raised(made, up)
    }

    /// The sign at least this high, around the axis unless it is the usual one.
    fn tall(&self, c: char, height: f32, s: Style) -> Made {
        let em = self.em(s);
        let Some(glyph) = self.font.glyph(c) else {
            return self
                .shaped(c.encode_utf8(&mut [0; 4]), 0, Look::default(), s)
                .made;
        };
        let usual = self.glyph(glyph, em);
        if usual.height() >= height {
            let is_bracket = matches!(class(c), Class::Open | Class::Close);
            return if is_bracket {
                self.centred(usual, s)
            } else {
                usual
            };
        }
        let Some(forms) = self.font.taller(glyph) else {
            return usual;
        };
        self.centred(self.grown(usual, forms, height, em, true), s)
    }

    /// The smallest form of this size, or one put together.
    fn grown(&self, usual: Made, forms: &Construction, size: f32, em: f32, upright: bool) -> Made {
        if let Some((g, _)) = forms.variants.iter().find(|(_, h)| h * em >= size) {
            return self.glyph(*g, em);
        }
        if forms.parts.iter().any(|p| p.advance > 0.0) {
            return self.assembled(forms, size, em, upright);
        }
        match forms.variants.last() {
            Some((g, _)) => self.glyph(*g, em),
            None => usual,
        }
    }

    fn assembled(&self, forms: &Construction, size: f32, em: f32, upright: bool) -> Made {
        let least = self.font.min_overlap.max(0.0);
        let sum = |extends: bool| -> (f32, usize) {
            let of = forms.parts.iter().filter(|p| p.extends == extends);
            of.fold((0.0, 0), |(w, n), p| (w + p.advance, n + 1))
        };
        let ((fixed, a), (repeated, b)) = (sum(false), sum(true));
        // The parts that repeat are taken as often as needed, and all
        // overlap by the same amount to come to the size asked for.
        let size = size / em;
        let length = |times: usize| {
            let joints = (a + b * times).saturating_sub(1);
            fixed + repeated * times as f32 - least * joints as f32
        };
        let gain = repeated - least * b as f32;
        let mut times = usize::from(b > 0 && a == 0);
        if gain > 0.0 && length(times) < size {
            let more = ((size - length(times)) / gain).ceil();
            times = (times + more as usize).min(MAX_PARTS / b.max(1));
        }
        let of = |p: &crate::font::AssemblyPart| if p.extends { times } else { 1 };
        let parts: Vec<_> = forms
            .parts
            .iter()
            .flat_map(|p| std::iter::repeat_n(*p, of(p)))
            .collect();
        let joints = parts.len().saturating_sub(1).max(1);
        let over = least + ((length(times) - size) / joints as f32).max(0.0);
        let mut out = Made::default();
        let mut at = 0.0;
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                let most = parts[i - 1].end.min(p.start).max(least);
                at -= over.min(most);
            }
            let m = self.font.metrics(p.glyph);
            let part = Part::Glyph {
                glyph: p.glyph,
                font: self.id,
                size: em,
                format: self.format,
            };
            let place = if upright {
                Point::new(0.0, -(at + m.descent) * em)
            } else {
                Point::new((at - m.left) * em, 0.0)
            };
            out.parts.push((place, part));
            if upright {
                out.width = out.width.max(m.advance * em);
            } else {
                out.ascent = if i == 0 {
                    m.ascent * em
                } else {
                    out.ascent.max(m.ascent * em)
                };
                out.descent = if i == 0 {
                    m.descent * em
                } else {
                    out.descent.max(m.descent * em)
                };
            }
            at += p.advance;
        }
        if upright {
            out.ascent = at * em;
        } else {
            out.width = at * em;
        }
        out
    }

    /// The sign at least this wide.
    fn wide(&self, c: char, width: f32, s: Style) -> Option<Made> {
        let em = self.em(s);
        let glyph = self.font.glyph(c)?;
        let usual = self.glyph(glyph, em);
        let made = match self.font.wider(glyph) {
            Some(forms) if usual.width < width => self.grown(usual, forms, width, em, false),
            _ => usual,
        };
        Some(made)
    }

    fn node(&mut self, i: usize, kind: &Kind, s: Style) -> Made {
        let em = self.em(s);
        match kind {
            Kind::Text(_) | Kind::Unknown(_) => Made::default(),
            Kind::Fraction { line, num, den } => {
                // The line stands out beyond one that is right above or below.
                let is_fraction = |r: &Row| matches!(r.as_slice(), [n] if matches!(n.kind, Kind::Fraction { .. }));
                let edge = if is_fraction(num) || is_fraction(den) {
                    0.1 * em
                } else {
                    0.0
                };
                let is_linear = matches!(line, FractionLine::Linear);
                let inner = if is_linear { s } else { s.part() };
                let num = self.slot(i, 0, num, inner);
                let den = self.slot(i, 1, den, if is_linear { s } else { inner.cramped() });
                self.fraction(*line, num, den, edge, s)
            }
            Kind::Script { base, sub, sup } => {
                let base = self.slot(i, 0, base, s);
                let sub = sub
                    .as_ref()
                    .map(|r| self.slot(i, 1, r, s.script().cramped()));
                let slot = 1 + usize::from(sub.is_some());
                let sup = sup.as_ref().map(|r| self.slot(i, slot, r, s.script()));
                self.scripts(base, sub, sup, s)
            }
            Kind::Before { sub, sup, base } => {
                let sub = self.slot(i, 0, sub, s.script().cramped());
                let sup = self.slot(i, 1, sup, s.script());
                let base = self.slot(i, 2, base, s);
                let (down, up) = self.script_shifts(&base, Some(&sub), Some(&sup), s);
                let w = sub.width.max(sup.width);
                let classes = base.classes;
                let mut out = Made {
                    width: w + base.width + base.italic,
                    ascent: base.ascent.max(up + sup.ascent),
                    descent: base.descent.max(down + sub.descent),
                    classes,
                    ..Made::default()
                };
                out.put(w - sub.width, down, sub);
                out.put(w - sup.width, -up, sup);
                out.put(w, 0.0, base);
                out
            }
            Kind::Root { degree, body } => {
                let small = Style {
                    level: 3,
                    ..s.cramped()
                };
                let degree = degree.as_ref().map(|d| self.slot(i, 0, d, small));
                let body = self.slot(i, usize::from(degree.is_some()), body, s.cramped());
                self.root(degree, body, s)
            }
            Kind::Nary {
                op,
                limits,
                sub,
                sup,
                body,
            } => {
                let sign = match self.font.glyph(*op) {
                    Some(g) if s.level == 0 => self.large(g, s),
                    Some(g) => self.glyph(g, em),
                    None => self.tall(*op, 0.0, s),
                };
                let below = sub
                    .as_ref()
                    .map(|r| self.slot(i, 0, r, s.script().cramped()));
                let slot = usize::from(below.is_some());
                let above = sup.as_ref().map(|r| self.slot(i, slot, r, s.script()));
                let slot = slot + usize::from(above.is_some());
                let body = self.slot(i, slot, body, s);
                if *limits && s.level == 0 || below.is_none() && above.is_none() {
                    let sign = self.limits(sign, below, above, s);
                    return self.beside(sign, body, s);
                }
                // The width of an integral has its slant in it already: the
                // lower limit goes back by it. What follows comes right after
                // the limits, as in Word.
                let mut sign = sign;
                sign.width -= sign.italic;
                let sign = self.scripts(sign, below, above, s);
                let right = body.right();
                let mut out = Made {
                    width: sign.width - self.c(s, C::SpaceAfterScript),
                    ..sign
                };
                append(&mut out, body);
                out.with(Class::Large, right)
            }
            Kind::Fenced {
                open,
                close,
                separator,
                grows,
                items,
            } => {
                let slots = items.iter().enumerate();
                let items: Vec<Made> = slots.map(|(n, r)| self.slot(i, n, r, s)).collect();
                self.fenced([*open, *separator, *close], *grows, items, s)
            }
            Kind::Function { name, body } => {
                let name = self.slot(i, 0, name, s);
                let body = self.slot(i, 1, body, s);
                self.beside(name, body, s)
            }
            Kind::Limit { upper, base, limit } => {
                let base = self.slot(i, 0, base, s);
                let limit = self.slot(i, 1, limit, s.script());
                let classes = base.classes;
                let (below, above) = if *upper {
                    (None, Some(limit))
                } else {
                    (Some(limit), None)
                };
                Made {
                    classes,
                    ..self.limits(base, below, above, s)
                }
            }
            Kind::Accent { mark, base } => {
                let base = self.slot(i, 0, base, s.cramped());
                self.accented(*mark, base, s)
            }
            Kind::Bar { over, base } => {
                let mut base = self.slot(i, 0, base, if *over { s.cramped() } else { s });
                base.width += base.italic;
                let w = base.width;
                let mut out = Made {
                    width: w,
                    ascent: base.ascent,
                    descent: base.descent,
                    ..Made::default()
                };
                if *over {
                    let rule = self.c(s, C::OverbarRule);
                    let y = base.ascent + self.c(s, C::OverbarGap) + rule;
                    out.rule(Rect::new(0.0, -y, w, rule), self.format);
                    out.ascent = y + self.c(s, C::OverbarExtra);
                } else {
                    let rule = self.c(s, C::UnderbarRule);
                    let y = base.descent + self.c(s, C::UnderbarGap);
                    out.rule(Rect::new(0.0, y, w, rule), self.format);
                    out.descent = y + rule + self.c(s, C::UnderbarExtra);
                }
                out.put(0.0, 0.0, base);
                out
            }
            Kind::Group { mark, over, base } => {
                let is_arrow = matches!(mark, '←'..='⇿' | '⟰'..='⟿');
                let inner = if is_arrow { s.script() } else { s };
                let base = self.slot(i, 0, base, inner);
                self.group(*mark, *over, base, is_arrow, s)
            }
            Kind::Matrix { columns, rows } => {
                let mut n = 0;
                let cells = rows.iter().map(|row| {
                    let cells = row.iter().map(|cell| {
                        n += 1;
                        self.slot(i, n - 1, cell, s.cell())
                    });
                    cells.collect()
                });
                let cells: Vec<Vec<Made>> = cells.collect();
                self.matrix(columns, cells, s)
            }
            Kind::Lines(rows) => {
                let mut cells = Vec::with_capacity(rows.len());
                for (n, row) in rows.iter().enumerate() {
                    self.path.push(Step { node: i, slot: n });
                    cells.push(self.pieces(row, s, Cut::Marks));
                    self.path.pop();
                }
                self.lines(cells, s)
            }
            Kind::Boxed {
                hidden,
                strikes,
                base,
            } => {
                let base = self.slot(i, 0, base, s);
                self.boxed(*hidden, *strikes, base, s)
            }
            Kind::Phantom { shown, none, base } => {
                let mut made = self.slot(i, 0, base, s);
                if !shown {
                    let stays = |p: &(Point, Part)| {
                        matches!(
                            p.1,
                            Part::Stop { .. } | Part::Row { .. } | Part::Empty { .. }
                        )
                    };
                    made.parts.retain(stays);
                }
                let [width, above, below] = *none;
                if width {
                    made.width = 0.0;
                    made.italic = 0.0;
                }
                if above {
                    made.ascent = 0.0;
                }
                if below {
                    made.descent = 0.0;
                }
                made
            }
        }
    }

    /// An operator or the name of a function, and what it is of.
    fn beside(&self, sign: Made, body: Made, s: Style) -> Made {
        let (n, also) = space(Class::Large, body.left());
        let gap = if also || s.level < 2 {
            n * self.em(s) / 18.0
        } else {
            0.0
        };
        let right = body.right();
        let mut out = sign;
        out.width += out.italic;
        out.single = None;
        out.italic = 0.0;
        out.accent = None;
        append(&mut out, Made { lead: gap, ..body });
        out.with(Class::Large, right)
    }

    fn fraction(&self, line: FractionLine, num: Made, den: Made, edge: f32, s: Style) -> Made {
        let em = self.em(s);
        let axis = self.c(s, C::Axis);
        let is_display = s.level == 0;
        let pick = |a: C, b: C| self.c(s, if is_display { a } else { b });
        match line {
            FractionLine::Linear | FractionLine::Skewed => {
                let is_skewed = line == FractionLine::Skewed;
                let (mut up, mut down) = (0.0, 0.0);
                if is_skewed {
                    // The upper part stands on the axis, the lower one hangs
                    // from it.
                    up = axis + num.descent + 0.05 * em;
                    down = (den.ascent - axis).max(0.0);
                }
                let above = (num.ascent + up).max(den.ascent - down) - axis;
                let below = (den.descent + down).max(num.descent - up) + axis;
                let slash = self.tall('/', 2.0 * above.max(below) * 0.95, s);
                let mut out = Made {
                    ascent: slash.ascent.max(above + axis),
                    descent: slash.descent.max(below - axis),
                    ..Made::default()
                };
                let closer = if is_skewed { 0.08 * em } else { 0.0 };
                let mut x = 0.0;
                for (made, y) in [(num, -up), (slash, 0.0), (den, down)] {
                    let w = made.width + made.italic;
                    out.put(x, y, made);
                    x += w - closer;
                }
                out.width = x + closer;
                out
            }
            FractionLine::Bar | FractionLine::None => {
                let (up, down);
                let rule = self.c(s, C::FractionRule);
                if line == FractionLine::Bar {
                    let gap = pick(C::NumeratorGapDisplay, C::NumeratorGap);
                    let least = axis + rule / 2.0 + gap + num.descent;
                    up = pick(C::NumeratorUpDisplay, C::NumeratorUp).max(least);
                    let gap = pick(C::DenominatorGapDisplay, C::DenominatorGap);
                    let least = den.ascent - axis + rule / 2.0 + gap;
                    down = pick(C::DenominatorDownDisplay, C::DenominatorDown).max(least);
                } else {
                    let a = pick(C::StackTopUpDisplay, C::StackTopUp);
                    let b = pick(C::StackBottomDownDisplay, C::StackBottomDown);
                    let gap = (a - num.descent) - (den.ascent - b);
                    let more = (pick(C::StackGapDisplay, C::StackGap) - gap).max(0.0) / 2.0;
                    (up, down) = (a + more, b + more);
                }
                let w = (num.width + num.italic).max(den.width + den.italic) + 2.0 * edge;
                let mut out = Made {
                    width: w,
                    ascent: up + num.ascent,
                    descent: down + den.descent,
                    ..Made::default()
                };
                if line == FractionLine::Bar {
                    out.rule(Rect::new(0.0, -axis - rule / 2.0, w, rule), self.format);
                }
                out.put((w - num.width) / 2.0, -up, num);
                out.put((w - den.width) / 2.0, down, den);
                out.with(Class::Inner, Class::Inner)
            }
        }
    }

    /// How far scripts go down and up.
    fn script_shifts(
        &self,
        base: &Made,
        sub: Option<&Made>,
        sup: Option<&Made>,
        s: Style,
    ) -> (f32, f32) {
        let (mut down, mut up) = (0.0f32, 0.0f32);
        let is_letter = base.height() < 1.2 * self.em(s);
        if let Some(sub) = sub {
            down = self
                .c(s, C::SubDown)
                .max(sub.ascent - self.c(s, C::SubTopMax));
            if !is_letter {
                down = down.max(base.descent + self.c(s, C::SubDropMin));
            }
        }
        if let Some(sup) = sup {
            let usual = if s.cramped { C::SupUpCramped } else { C::SupUp };
            up = self
                .c(s, usual)
                .max(sup.descent + self.c(s, C::SupBottomMin));
            if !is_letter {
                up = up.max(base.ascent - self.c(s, C::SupDropMax));
            }
            // Primes are high up by themselves.
            if sup.single.is_some() && sup.descent < -0.3 * self.em(s.script()) {
                up = (up + sup.descent).max(0.0);
            }
        }
        if let (Some(sub), Some(sup)) = (sub, sup) {
            let gap = (up - sup.descent) - (sub.ascent - down);
            let lacking = self.c(s, C::SubSupGapMin) - gap;
            if lacking > 0.0 {
                let room = self.c(s, C::SupBottomMaxWithSub) - (up - sup.descent);
                let raise = room.clamp(0.0, lacking);
                up += raise;
                down += lacking - raise;
            }
        }
        (down, up)
    }

    fn scripts(&self, base: Made, sub: Option<Made>, sup: Option<Made>, s: Style) -> Made {
        if sub.is_none() && sup.is_none() {
            return base;
        }
        let em = self.em(s);
        let (down, up) = self.script_shifts(&base, sub.as_ref(), sup.as_ref(), s);
        let classes = base.classes;
        let mut out = Made {
            width: base.width,
            ascent: base.ascent,
            descent: base.descent,
            classes,
            ..Made::default()
        };
        // Scripts slide in where the letter leaves room.
        let kern = |script: &Made, corner: Corner, other: Corner, heights: [f32; 2], shift: f32| {
            let inner = self.em(s.script());
            let at = |h: f32| {
                let own = base
                    .single
                    .map_or(0.0, |g| self.font.kern(g, corner, h / em) * em);
                let its = script.single.map_or(0.0, |g| {
                    self.font.kern(g, other, (h - shift) / inner) * inner
                });
                own + its
            };
            at(heights[0]).max(at(heights[1]))
        };
        let mut width = base.width + if sup.is_some() { base.italic } else { 0.0 };
        if let Some(sub) = sub {
            let heights = [sub.ascent - down, -base.descent];
            let x = base.width + kern(&sub, Corner::BottomRight, Corner::TopLeft, heights, -down);
            width = width.max(x + sub.width + sub.italic);
            out.descent = out.descent.max(down + sub.descent);
            out.ascent = out.ascent.max(sub.ascent - down);
            out.put(x, down, sub);
        }
        if let Some(sup) = sup {
            let heights = [up - sup.descent, base.ascent];
            let x = base.width
                + base.italic
                + kern(&sup, Corner::TopRight, Corner::BottomLeft, heights, up);
            width = width.max(x + sup.width + sup.italic);
            out.ascent = out.ascent.max(up + sup.ascent);
            out.descent = out.descent.max(sup.descent - up);
            out.put(x, -up, sup);
        }
        out.width = width + self.c(s, C::SpaceAfterScript);
        out.put(0.0, 0.0, base);
        out
    }

    /// Something above and below.
    fn limits(&self, base: Made, below: Option<Made>, above: Option<Made>, s: Style) -> Made {
        let lean = base.italic / 2.0;
        let middle = (base.width
            + if base.single.is_some() {
                0.0
            } else {
                base.italic
            })
            / 2.0;
        let mut left = 0.0f32;
        let mut right = base.width;
        let above_x = above.as_ref().map(|m| middle + lean - m.width / 2.0);
        let below_x = below.as_ref().map(|m| middle - lean - m.width / 2.0);
        for (x, m) in [(above_x, &above), (below_x, &below)] {
            if let (Some(x), Some(m)) = (x, m) {
                left = left.min(x);
                right = right.max(x + m.width);
            }
        }
        let mut out = Made {
            width: right - left,
            ascent: base.ascent,
            descent: base.descent,
            ..Made::default()
        };
        if let (Some(m), Some(x)) = (above, above_x) {
            let gap = (self.c(s, C::UpperLimitGap) + m.descent).max(self.c(s, C::UpperLimitRise));
            let up = base.ascent + gap;
            out.ascent = up + m.ascent;
            out.put(x - left, -up, m);
        }
        if let (Some(m), Some(x)) = (below, below_x) {
            let gap = (self.c(s, C::LowerLimitGap) + m.ascent).max(self.c(s, C::LowerLimitDrop));
            let down = base.descent + gap;
            out.descent = down + m.descent;
            out.put(x - left, down, m);
        }
        out.put(-left, 0.0, base);
        out
    }

    fn root(&self, degree: Option<Made>, mut body: Made, s: Style) -> Made {
        let em = self.em(s);
        body.width += body.italic;
        let rule = self.c(s, C::RadicalRule);
        let mut gap = self.c(
            s,
            if s.level == 0 {
                C::RadicalGapDisplay
            } else {
                C::RadicalGap
            },
        );
        // The sign covers at least a letter, so that roots beside each other
        // are alike.
        let (ascent, descent) = (body.ascent.max(0.5 * em), body.descent.max(0.0));
        let sign = self.tall('√', ascent + descent + gap + rule, s);
        let height = sign.height();
        gap += ((height - rule - ascent - descent - gap) / 2.0).max(0.0);
        let top = ascent + gap + rule;
        let up = top - sign.ascent;
        let mut x = 0.0;
        let mut out = Made {
            ascent: top + self.c(s, C::RadicalExtra),
            descent: (height - top).max(descent),
            ..Made::default()
        };
        if let Some(degree) = degree {
            let before = self.c(s, C::KernBeforeDegree);
            let after = self.c(s, C::KernAfterDegree);
            let raise = top - height + self.font.constants.degree_raise * height + degree.descent;
            x = (before + degree.width + after).max(0.0);
            let at = x - after - degree.width;
            out.ascent = out.ascent.max(raise + degree.ascent);
            out.put(at, -raise, degree);
        }
        let start = x + sign.width;
        out.rule(Rect::new(start, -top, body.width, rule), self.format);
        out.width = start + body.width;
        out.put(x, -up, sign);
        out.put(start, 0.0, body);
        out
    }

    fn fenced(&self, signs: [Option<char>; 3], grows: bool, items: Vec<Made>, s: Style) -> Made {
        let axis = self.c(s, C::Axis);
        let above = items.iter().map(|m| m.ascent).fold(0.0, f32::max) - axis;
        let below = items.iter().map(|m| m.descent).fold(0.0, f32::max) + axis;
        // It may stay a little smaller than what is in it, as in Word.
        let height = if grows {
            2.0 * above.max(below) * 0.88
        } else {
            0.0
        };
        let [open, separator, close] = signs.map(|c| c.map(|c| self.tall(c, height, s)));
        // Grown brackets stand off a little from letters, others do not.
        let usual = |c: Option<char>| c.and_then(|c| self.font.glyph(c));
        let is_grown = |made: &Option<Made>, c| {
            made.as_ref()
                .is_some_and(|m| m.single != usual(c) && !m.parts.is_empty())
        };
        let is_grown = is_grown(&open, signs[0]) || is_grown(&close, signs[2]);
        let mut out = open.unwrap_or_default();
        out.single = None;
        out.accent = None;
        out.width += std::mem::take(&mut out.italic);
        let last = items.len().saturating_sub(1);
        for (i, item) in items.into_iter().enumerate() {
            append(&mut out, item);
            if i < last
                && let (Some(c), Some(_)) = (signs[1], &separator)
            {
                let gap = match class(c) {
                    Class::Usual | Class::Open | Class::Close => 0.17 * self.em(s),
                    _ => 0.0,
                };
                append(
                    &mut out,
                    Made {
                        lead: gap,
                        ..self.tall(c, height, s)
                    },
                );
                out.width += gap.max(0.17 * self.em(s));
            }
        }
        if let Some(close) = close {
            append(&mut out, close);
        }
        let class = |c: Option<char>, class| match c {
            Some(_) if is_grown => Class::Inner,
            Some(_) => class,
            None => Class::Usual,
        };
        let left = class(signs[0], Class::Open);
        let right = class(signs[2], Class::Close);
        out.with(left, right)
    }

    fn accented(&self, mark: char, base: Made, s: Style) -> Made {
        let em = self.em(s);
        let classes = base.classes;
        let Some(glyph) = self.font.glyph(mark) else {
            return base;
        };
        // The widest that does not stand out.
        let mut sign = self.glyph(glyph, em);
        if base.single.is_none()
            && let Some(forms) = self.font.wider(glyph)
        {
            let ink = |g: u32| {
                let m: Metrics = self.font.metrics(g);
                (m.right - m.left) * em
            };
            let fitting = forms
                .variants
                .iter()
                .rev()
                .find(|(g, _)| ink(*g) <= base.width);
            let is_whole = fitting.is_some_and(|(g, _)| ink(*g) > 0.9 * base.width);
            if let Some((g, _)) = fitting {
                sign = self.glyph(*g, em);
            }
            if !is_whole && forms.parts.iter().any(|p| p.extends && p.advance > 0.0) {
                sign = self.assembled(forms, base.width, em, false);
                sign.accent = Some(sign.width / 2.0);
            }
        }
        let at = match base.single {
            Some(_) => base.accent.unwrap_or(base.width / 2.0),
            None => (base.width + base.italic) / 2.0,
        };
        let x = at - sign.accent.unwrap_or(sign.width / 2.0);
        // Signs from here on stand below.
        let is_below =
            matches!(mark, '\u{316}'..='\u{319}' | '\u{323}'..='\u{333}' | '\u{20EC}'..='\u{20EF}');
        let up = if is_below {
            -base.descent
        } else {
            base.ascent - base.ascent.min(self.c(s, C::AccentBase))
        };
        let mut out = Made {
            width: base.width,
            ascent: base.ascent.max(up + sign.ascent),
            descent: base.descent.max(sign.descent - up),
            single: base.single,
            italic: base.italic,
            accent: base.accent,
            classes,
            ..Made::default()
        };
        out.put(x, -up, sign);
        out.put(0.0, 0.0, base);
        out
    }

    fn group(&self, mark: char, over: bool, mut base: Made, is_arrow: bool, s: Style) -> Made {
        base.width += std::mem::take(&mut base.italic);
        let em = self.em(s);
        let least = if is_arrow {
            base.width + 0.6 * em
        } else {
            base.width
        };
        let Some(sign) = self.wide(mark, least, s) else {
            return base;
        };
        let width = base.width.max(sign.width);
        let (x, sx) = ((width - base.width) / 2.0, (width - sign.width) / 2.0);
        let mut out = Made {
            width,
            ..Made::default()
        };
        if is_arrow {
            // The arrow keeps its place in the line; the words go to it.
            let gap = 0.12 * em;
            let y = if over {
                sign.descent + gap + base.ascent
            } else {
                -(sign.ascent + gap + base.descent)
            };
            out.ascent = sign.ascent.max(base.ascent - y);
            out.descent = sign.descent.max(base.descent + y);
            out.put(sx, 0.0, sign);
            out.put(x, y, base);
            return out.with(Class::Relation, Class::Relation);
        }
        if over {
            let up = base.ascent + self.c(s, C::StretchGapAbove) + sign.descent;
            out.ascent = up + sign.ascent;
            out.descent = base.descent;
            out.put(sx, -up, sign);
        } else {
            let down = base.descent + self.c(s, C::StretchGapBelow) + sign.ascent;
            out.ascent = base.ascent;
            out.descent = down + sign.descent;
            out.put(sx, down, sign);
        }
        out.put(x, 0.0, base);
        out
    }

    /// The baselines of rows below each other, all around the axis; also the
    /// height and the depth of all.
    fn stacked(&self, sizes: &[(f32, f32)], s: Style) -> (Vec<f32>, f32, f32) {
        let (gap, line) = self.line_distance(s);
        let mut at = Vec::with_capacity(sizes.len());
        let mut y = 0.0;
        for (i, (ascent, _)) in sizes.iter().enumerate() {
            if i > 0 {
                y += (sizes[i - 1].1 + ascent + gap).max(line);
            }
            at.push(y);
        }
        let em = self.em(s);
        let top = sizes.first().map_or(0.0, |z| z.0.max(0.6 * em));
        let bottom = y + sizes.last().map_or(0.0, |z| z.1.max(0.1 * em));
        let up = self.c(s, C::Axis) + (bottom - top) / 2.0;
        for y in &mut at {
            *y -= up;
        }
        (at, top + up, bottom - up)
    }

    fn matrix(&self, columns: &[Align], rows: Vec<Vec<Made>>, s: Style) -> Made {
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f32; count];
        for row in &rows {
            for (w, cell) in widths.iter_mut().zip(row) {
                *w = w.max(cell.width + cell.italic);
            }
        }
        let sizes: Vec<(f32, f32)> = rows.iter().map(|r| size_of(r)).collect();
        let (at, ascent, descent) = self.stacked(&sizes, s);
        let gap = self.em(s);
        let mut out = Made {
            width: widths.iter().sum::<f32>() + gap * count.saturating_sub(1) as f32,
            ascent,
            descent,
            ..Made::default()
        };
        for (row, y) in rows.into_iter().zip(at) {
            let mut x = 0.0;
            for (i, cell) in row.into_iter().enumerate() {
                let free = widths[i] - cell.width - cell.italic;
                let dx = match columns.get(i).copied().unwrap_or_default() {
                    Align::Left => 0.0,
                    Align::Center => free / 2.0,
                    Align::Right => free,
                };
                out.put(x + dx, y, cell);
                x += widths[i] + gap;
            }
        }
        out
    }

    /// Equations below each other: the pieces between the signs `&` stand to
    /// the right and to the left of a common place in turn.
    fn lines(&self, rows: Vec<Vec<Made>>, s: Style) -> Made {
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f32; count];
        for row in &rows {
            for (w, piece) in widths.iter_mut().zip(row) {
                *w = w.max(piece.width);
            }
        }
        let sizes: Vec<(f32, f32)> = rows.iter().map(|r| size_of(r)).collect();
        let (at, ascent, descent) = self.stacked(&sizes, s);
        let width = widths.iter().sum::<f32>();
        let mut out = Made {
            width,
            ascent,
            descent,
            ..Made::default()
        };
        for (row, y) in rows.into_iter().zip(at) {
            let mut x = 0.0;
            for (i, piece) in row.into_iter().enumerate() {
                let free = widths[i] - piece.width;
                let dx = match (count, i % 2) {
                    (1, _) => free / 2.0,
                    (_, 0) => free,
                    _ => 0.0,
                };
                out.put(x + dx, y, piece);
                x += widths[i];
            }
        }
        out
    }

    fn boxed(&self, hidden: [bool; 4], strikes: [bool; 4], base: Made, s: Style) -> Made {
        let em = self.em(s);
        let rule = self.c(s, C::FractionRule);
        let edge = if hidden.iter().all(|h| *h) {
            0.0
        } else {
            0.15 * em
        };
        let w = base.width + base.italic + 2.0 * edge;
        let (ascent, descent) = (base.ascent + edge, base.descent + edge);
        let h = ascent + descent;
        let mut out = Made {
            width: w,
            ascent,
            descent,
            ..Made::default()
        };
        let sides = [
            Rect::new(0.0, -ascent, w, rule),
            Rect::new(0.0, descent - rule, w, rule),
            Rect::new(0.0, -ascent, rule, h),
            Rect::new(w - rule, -ascent, rule, h),
        ];
        for (r, hidden) in sides.into_iter().zip(hidden) {
            if !hidden {
                out.rule(r, self.format);
            }
        }
        out.put(edge, 0.0, base);
        let [level, upright, rising, falling] = strikes;
        if level {
            out.rule(
                Rect::new(0.0, (descent - ascent - rule) / 2.0, w, rule),
                self.format,
            );
        }
        if upright {
            out.rule(Rect::new((w - rule) / 2.0, -ascent, rule, h), self.format);
        }
        for (is_there, from, to) in [
            (rising, Point::new(0.0, descent), Point::new(w, -h)),
            (falling, Point::new(0.0, -ascent), Point::new(w, h)),
        ] {
            if is_there {
                let part = Part::Stroke {
                    to: vec![to],
                    width: rule,
                    format: self.format,
                };
                out.parts.push((from, part));
            }
        }
        out
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x, y, right - x, bottom - y)
}

fn size_of(row: &[Made]) -> (f32, f32) {
    row.iter()
        .fold((0.0, 0.0), |(a, d), m| (m.ascent.max(a), m.descent.max(d)))
}

fn raised(made: Made, up: f32) -> Made {
    let mut out = Made {
        parts: Vec::new(),
        ascent: made.ascent + up,
        descent: made.descent - up,
        ..made
    };
    out.put(
        0.0,
        -up,
        Made {
            parts: made.parts,
            ..Made::default()
        },
    );
    out
}

/// Puts `next` with its space at the end of `line`.
fn append(line: &mut Made, next: Made) {
    let x = line.width + next.lead;
    line.width = x + next.width + next.italic;
    line.ascent = line.ascent.max(next.ascent);
    line.descent = line.descent.max(next.descent);
    line.put(x, 0.0, next);
}

/// A plus with nothing on one side is a sign of what is on the other.
fn operators(atoms: &mut [Atom]) {
    let mut before = None;
    for i in 0..atoms.len() {
        if atoms[i].is_mark {
            continue;
        }
        let next = atoms[i + 1..]
            .iter()
            .find(|a| !a.is_mark)
            .map(|a| a.made.left());
        let made = &mut atoms[i].made;
        if made.left() == Class::Binary {
            use Class::*;
            let starts = matches!(
                before,
                None | Some(Binary | Large | Relation | Open | Comma)
            );
            let ends = matches!(next, None | Some(Relation | Close | Comma));
            if starts || ends {
                made.classes = Some((Usual, Usual));
            }
        }
        before = Some(made.right());
    }
}

/// The width of a space in em.
fn blank(c: char) -> Option<f32> {
    Some(match c {
        ' ' | '\u{A0}' => 0.25,
        '\u{2003}' | '\u{2001}' => 1.0,
        '\u{2002}' | '\u{2000}' => 0.5,
        '\u{2004}' => 1.0 / 3.0,
        '\u{2005}' => 5.0 / 18.0,
        '\u{2006}' | '\u{2009}' | '\u{202F}' => 1.0 / 6.0,
        '\u{200A}' => 1.0 / 18.0,
        '\u{205F}' => 4.0 / 18.0,
        '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' => 0.0,
        c if c.is_control() => 0.0,
        _ => return None,
    })
}

/// The sign that is meant by one of the keyboard.
fn usual_sign(c: char) -> char {
    match c {
        '-' => '−',
        '*' => '∗',
        '\'' => '′',
        _ => c,
    }
}
