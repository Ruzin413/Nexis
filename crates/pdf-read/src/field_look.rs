//! Draws form fields that have no picture yet or a new value.

use std::collections::HashMap;
use std::fmt::Write;

use ed_render::PathCmd;

use crate::annotations::{color_operator, form};
use crate::document::Document;
use crate::font::Font;
use crate::forms::{COMB, COMBO, MULTILINE, PASSWORD, PUSH_BUTTON, RADIO};
use crate::object::{Dict, Object, Stream};
use crate::parse::{Parser, Token};

/// More text than any field shows.
const MAX_SHOWN: usize = 20_000;
const MAX_LINES: usize = 2000;
/// Distance between the baselines of lines, in font sizes.
const LEADING: f64 = 1.25;

/// A line of text as outlines for a font size of 1. As in the display list,
/// y grows downwards; the baseline is at 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedLine {
    pub width: f64,
    pub path: Vec<PathCmd>,
}

/// Gives the outlines of a line of text, or `None` if it cannot.
pub type ShapeText<'a> = &'a dyn Fn(&str) -> Option<ShapedLine>;

/// Writes text into a content stream.
enum Pen<'a> {
    Font {
        /// The name in the resources.
        name: String,
        object: Object,
        /// Code and width of each character.
        codes: HashMap<char, (u8, f64)>,
    },
    Shaped(ShapeText<'a>),
}

impl Pen<'_> {
    fn width(&self, text: &str) -> Option<f64> {
        match self {
            Self::Font { codes, .. } => text.chars().map(|c| Some(codes.get(&c)?.1)).sum(),
            Self::Shaped(_) if text.is_empty() => Some(0.0),
            Self::Shaped(shape) => shape(text).map(|line| line.width),
        }
    }

    fn write(&self, out: &mut String, text: &str, x: f64, y: f64, size: f64) -> Option<()> {
        match self {
            Self::Font { name, codes, .. } => {
                let _ = write!(out, "BT /{name} {size:.3} Tf {x:.3} {y:.3} Td <");
                for c in text.chars() {
                    let _ = write!(out, "{:02X}", codes.get(&c)?.0);
                }
                out.push_str("> Tj ET\n");
            }
            Self::Shaped(_) if text.is_empty() => {}
            Self::Shaped(shape) => {
                let line = shape(text)?;
                let place =
                    |p: &ed_render::Point| [x + f64::from(p.x) * size, y - f64::from(p.y) * size];
                let curve = |out: &mut String, a: [f64; 2], b: [f64; 2], end: [f64; 2]| {
                    for [x, y] in [a, b, end] {
                        let _ = write!(out, "{x:.3} {y:.3} ");
                    }
                    out.push_str("c\n");
                };
                let mut from = [0.0; 2];
                for cmd in &line.path {
                    match cmd {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                            from = place(p);
                            let is_move = matches!(cmd, PathCmd::MoveTo(_));
                            let word = if is_move { 'm' } else { 'l' };
                            let _ = writeln!(out, "{:.3} {:.3} {word}", from[0], from[1]);
                        }
                        PathCmd::CubicTo(a, b, end) => {
                            from = place(end);
                            curve(out, place(a), place(b), from);
                        }
                        PathCmd::QuadTo(control, end) => {
                            let (control, end) = (place(control), place(end));
                            let near = |p: [f64; 2]| {
                                [0, 1].map(|i| p[i] + (control[i] - p[i]) * 2.0 / 3.0)
                            };
                            curve(out, near(from), near(end), end);
                            from = end;
                        }
                        PathCmd::Close => out.push_str("h\n"),
                    }
                }
                if !line.path.is_empty() {
                    out.push_str("f\n");
                }
            }
        }
        Some(())
    }

    /// Breaks text into lines of at most `width` font sizes.
    fn lines(&self, text: &str, width: f64) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            let mut used = 0.0;
            for word in paragraph.split_inclusive(' ') {
                if out.len() >= MAX_LINES {
                    return Some(out);
                }
                let whole = self.width(word)?;
                // A space at the end of a line takes no room.
                let bare = self.width(word.trim_end_matches(' '))?;
                if used + bare > width && !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                if bare > width
                    && let Self::Font { codes, .. } = self
                {
                    for c in word.chars() {
                        let one = codes.get(&c)?.1;
                        if used + one > width && !line.is_empty() {
                            out.push(std::mem::take(&mut line));
                            used = 0.0;
                        }
                        line.push(c);
                        used += one;
                    }
                    continue;
                }
                line += word;
                used += whole;
            }
            out.push(line);
        }
        Some(out)
    }
}

/// What the default appearance string of a field asks for.
struct Wanted {
    font: String,
    size: f64,
    /// Operators that set the colour.
    color: String,
}

fn parse_wanted(text: &[u8]) -> Wanted {
    let mut wanted = Wanted {
        font: String::new(),
        size: 0.0,
        color: String::new(),
    };
    let mut parser = Parser::new(text, 0);
    let mut operands: Vec<Object> = Vec::new();
    loop {
        match parser.token() {
            Token::End => return wanted,
            Token::Keyword(word) => {
                match (word, operands.as_slice()) {
                    (b"Tf", [.., Object::Name(name), size]) => {
                        wanted.font = String::from_utf8_lossy(name).into_owned();
                        let size = size.as_number().unwrap_or(0.0).abs();
                        wanted.size = if size.is_finite() {
                            size.min(1000.0)
                        } else {
                            0.0
                        };
                    }
                    (b"g" | b"rg" | b"k", values) => {
                        let values: Vec<f64> =
                            values.iter().filter_map(Object::as_number).collect();
                        if let Some(color) = color_operator(&values, false) {
                            wanted.color = color;
                        }
                    }
                    _ => {}
                }
                operands.clear();
            }
            token => match parser.object_from(token, 0) {
                Ok(object) if operands.len() < 16 => operands.push(object),
                _ => {}
            },
        }
    }
}

impl Document {
    /// Reads a font for writing; only those with one byte for each character.
    fn font_pen<'a>(&self, name: &str, object: Object, text: &str) -> Option<Pen<'a>> {
        let Ok(Object::Dict(mut dict)) = self.resolve(&object) else {
            return None;
        };
        let base = self.lookup(&dict, "BaseFont").ok()?;
        let subtype = self.lookup(&dict, "Subtype").ok()?;
        // Embedded parts of a font may lack the letters.
        if base.as_name()?.get(6) == Some(&b'+')
            || !(subtype.is_name("Type1") || subtype.is_name("TrueType"))
            || !name.bytes().all(crate::parse::is_regular)
            || name.contains('#')
            || name.is_empty()
        {
            return None;
        }
        // The encoding says it all.
        dict.remove("ToUnicode");
        let font = Font::load(self, &dict, &mut 0);
        let mut codes = HashMap::new();
        for code in 32u8..=255 {
            let shown = font.text(code.into());
            let mut chars = shown.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && c != char::REPLACEMENT_CHARACTER
            {
                let width = font.next(&mut &[code][..]).advance;
                codes.entry(c).or_insert((code, width.max(0.0)));
            }
        }
        let knows = |c: char| c == '\n' || codes.contains_key(&c);
        text.chars().all(knows).then(|| Pen::Font {
            name: name.to_owned(),
            object,
            codes,
        })
    }

    fn pen<'a>(&self, wanted: &Wanted, text: &str, shape: ShapeText<'a>) -> Option<Pen<'a>> {
        let resources = self.lookup(&self.form_dict(), "DR").unwrap_or(Object::Null);
        let own = || {
            let fonts = self.lookup(resources.as_dict()?, "Font").ok()?;
            let font = fonts.as_dict()?.get(&wanted.font)?.clone();
            self.font_pen(&wanted.font, font, text)
        };
        let plain = || {
            let mut dict = Dict::default();
            dict.set("Type", Object::name("Font"));
            dict.set("Subtype", Object::name("Type1"));
            dict.set("BaseFont", Object::name("Helvetica"));
            dict.set("Encoding", Object::name("WinAnsiEncoding"));
            self.font_pen("Helvetica", Object::Dict(dict), text)
        };
        own()
            .or_else(plain)
            .or_else(|| shape(text.lines().next()?).map(|_| Pen::Shaped(shape)))
    }

    /// Draws a widget as its field and its own attributes say. `None` if its
    /// text cannot be written, and for signatures.
    pub(crate) fn widget_look(&self, dict: &Dict, shape: ShapeText) -> Option<Stream> {
        let get = |key: &str| self.lookup(dict, key).unwrap_or(Object::Null);
        let rect = self.rect(&get("Rect"))?;
        let looks = match get("MK") {
            Object::Dict(looks) => looks,
            _ => Dict::default(),
        };
        let look = |key: &str| self.lookup(&looks, key).unwrap_or(Object::Null);
        let color = |key: &str, stroke: bool| {
            let color = look(key);
            let count = color.as_array()?.len();
            color_operator(&self.numbers_of(&color, count)?, stroke)
        };
        let turn = look("R").as_int().unwrap_or(0).rem_euclid(360);
        let (w, h) = match turn {
            90 | 270 => (rect.height(), rect.width()),
            _ => (rect.width(), rect.height()),
        };
        let flags = self.field_flags(dict);
        let kind = self.field_value(dict, "FT");
        let kind = kind.as_name()?;
        if kind == b"Sig" {
            return None;
        }
        let is_radio = kind == b"Btn" && flags & (RADIO | PUSH_BUTTON) == RADIO;

        let style = get("BS");
        let style = style.as_dict();
        let line = color("BC", true);
        let border = if line.is_none() {
            0.0
        } else {
            let width = style.and_then(|style| self.lookup(style, "W").ok()?.as_number());
            width.unwrap_or(1.0).clamp(0.0, w.min(h) / 4.0)
        };
        let mut out = String::new();
        let half = border / 2.0;
        let outline = if is_radio {
            circle(w / 2.0, h / 2.0, w.min(h) / 2.0 - half)
        } else {
            let (w, h) = (w - border, h - border);
            format!("{half:.3} {half:.3} {w:.3} {h:.3} re ")
        };
        if let Some(fill) = color("BG", false) {
            let _ = writeln!(out, "q {fill}{outline}f Q");
        }
        if let Some(line) = line.filter(|_| border > 0.0) {
            let _ = writeln!(out, "q {line}{border:.3} w {outline}S Q");
        }

        let wanted = {
            let own = self.field_value(dict, "DA");
            let own = match own {
                Object::Null => self.lookup(&self.form_dict(), "DA").unwrap_or(own),
                own => own,
            };
            parse_wanted(own.as_string().unwrap_or_default())
        };
        let mut fonts = Dict::default();
        if kind == b"Btn" && flags & PUSH_BUTTON == 0 {
            let state = get("AS");
            if state.as_name().is_some_and(|state| state != b"Off") {
                let sign = look("CA");
                let sign = sign.as_string().and_then(<[u8]>::first).copied();
                let sign = sign.unwrap_or(if is_radio { b'l' } else { b'4' });
                let _ = writeln!(out, "q {}{} Q", wanted.color, mark(sign, w, h, border));
            }
        } else {
            let mut texts = if kind == b"Btn" {
                vec![self.field_text(&look("CA")).unwrap_or_default()]
            } else {
                self.field_values(dict)
            };
            for text in &mut texts {
                if let Some((end, _)) = text.char_indices().nth(MAX_SHOWN) {
                    text.truncate(end);
                }
                *text = text
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .replace('\t', " ");
                if flags & PASSWORD != 0 && kind == b"Tx" {
                    *text = "*".repeat(text.chars().count());
                }
            }
            let is_list = kind == b"Ch" && flags & COMBO == 0;
            let mut body = String::new();
            let pen = if is_list {
                self.draw_list(dict, &texts, [w, h, border], &wanted, shape, &mut body)?
            } else {
                let text = texts.into_iter().next().unwrap_or_default();
                if text.is_empty() {
                    None
                } else {
                    let align = if kind == b"Btn" {
                        1
                    } else {
                        let own = self.field_value(dict, "Q").as_int();
                        let all = || self.lookup(&self.form_dict(), "Q").ok()?.as_int();
                        own.or_else(all).unwrap_or(0)
                    };
                    let pen = self.pen(&wanted, &text, shape)?;
                    let cells = (kind == b"Tx" && flags & COMB != 0)
                        .then(|| self.field_value(dict, "MaxLen").as_int())
                        .flatten()
                        .filter(|cells| (1..=10_000).contains(cells));
                    let text_box = TextBox {
                        w,
                        h,
                        border,
                        align,
                        size: wanted.size,
                        is_multiline: kind == b"Tx" && flags & MULTILINE != 0,
                        cells: cells.map(|cells| cells as usize),
                    };
                    text_box.draw(&pen, &text, &mut body)?;
                    Some(pen)
                }
            };
            if let Some(Pen::Font { name, object, .. }) = pen {
                fonts.set(&name, object);
            }
            let (x, w, h) = (border, w - 2.0 * border, h - 2.0 * border);
            let color = &wanted.color;
            let _ = writeln!(
                out,
                "/Tx BMC q {x:.3} {x:.3} {w:.3} {h:.3} re W n {color}{body}Q EMC"
            );
        }

        let mut resources = Dict::default();
        resources.set("Font", Object::Dict(fonts));
        let mut stream = form(&[0.0, 0.0, w, h], resources, out);
        let matrix = match turn {
            90 => [0.0, 1.0, -1.0, 0.0, h, 0.0],
            180 => [-1.0, 0.0, 0.0, -1.0, w, h],
            270 => [0.0, -1.0, 1.0, 0.0, 0.0, w],
            _ => return Some(stream),
        };
        stream.dict.set("Matrix", Object::numbers(&matrix));
        Some(stream)
    }

    /// The options of a list, the chosen ones marked. Starts with the option
    /// that the field was scrolled to, or the first chosen one.
    fn draw_list<'a>(
        &self,
        dict: &Dict,
        chosen: &[String],
        [w, h, border]: [f64; 3],
        wanted: &Wanted,
        shape: ShapeText<'a>,
        out: &mut String,
    ) -> Option<Option<Pen<'a>>> {
        let size = if wanted.size > 0.0 { wanted.size } else { 12.0 };
        let height = size * LEADING;
        let count = (h / height).ceil().clamp(1.0, 1000.0) as usize;
        let whole = (h / height).floor().max(1.0) as usize;
        let choices = self.field_choices(dict);
        let is_chosen = |text: &str| chosen.iter().any(|chosen| chosen == text);
        let mut top = self.field_value(dict, "TI").as_int().unwrap_or(0).max(0) as usize;
        let first = choices.iter().position(|choice| is_chosen(&choice.shown));
        if let Some(first) = first
            && !(top..top + whole).contains(&first)
        {
            top = first;
        }
        let top = top.min(choices.len().saturating_sub(whole));
        let shown = choices.iter().skip(top).take(count);
        let shown: Vec<String> = shown
            .map(|choice| choice.shown.replace(['\n', '\r', '\t'], " "))
            .collect();
        if shown.is_empty() {
            return Some(None);
        }
        let pen = self.pen(wanted, &shown.join("\n"), shape)?;
        for (row, text) in shown.iter().enumerate() {
            let y = h - border - (row + 1) as f64 * height;
            if is_chosen(text) {
                let _ = writeln!(
                    out,
                    "q 0.6 0.757 0.855 rg {border:.3} {y:.3} {w:.3} {height:.3} re f Q"
                );
            }
            pen.write(out, text, border + 2.0, y + 0.3 * size, size)?;
        }
        Some(Some(pen))
    }
}

struct TextBox {
    w: f64,
    h: f64,
    border: f64,
    /// 0 left, 1 centred, 2 right.
    align: i64,
    /// 0: as large as fits.
    size: f64,
    is_multiline: bool,
    /// Every character has a cell of its own.
    cells: Option<usize>,
}

impl TextBox {
    fn draw(&self, pen: &Pen, text: &str, out: &mut String) -> Option<()> {
        let pad = 2.0 * self.border.max(1.0);
        let room = (self.w - 2.0 * pad).max(1.0);
        let inner = (self.h - 2.0 * self.border).max(1.0);
        let place = |width: f64| match self.align {
            1 => (self.w - width) / 2.0,
            2 => self.w - pad - width,
            _ => pad,
        };
        if self.is_multiline {
            let mut size = if self.size > 0.0 { self.size } else { 12.0 };
            let mut lines = pen.lines(text, room / size)?;
            while self.size <= 0.0
                && size > 4.0
                && lines.len() as f64 * size * LEADING > self.h - 2.0 * pad
            {
                size -= 1.0;
                lines = pen.lines(text, room / size)?;
            }
            let mut y = self.h - pad - size;
            for line in &lines {
                if y < -size {
                    break;
                }
                let line = line.trim_end_matches(' ');
                pen.write(out, line, place(pen.width(line)? * size), y, size)?;
                y -= size * LEADING;
            }
            return Some(());
        }
        let text = &text.replace('\n', " ");
        let width = pen.width(text)?;
        let mut size = self.size;
        if size <= 0.0 {
            let fitting = if width > 0.0 { room / width } else { inner };
            size = (inner / 1.35).min(fitting).max(4.0).min(inner);
        }
        // Capital letters are about 0.7 high.
        let y = self.h / 2.0 - 0.35 * size;
        if let (Some(cells), Pen::Font { codes, .. }) = (self.cells, pen) {
            let cell = self.w / cells as f64;
            let count = text.chars().count();
            let skipped = match self.align {
                1 => cells.saturating_sub(count) / 2,
                2 => cells.saturating_sub(count),
                _ => 0,
            };
            for (index, c) in text.chars().enumerate().take(cells) {
                let left = ((index + skipped) as f64 + 0.5) * cell;
                let x = left - codes.get(&c)?.1 * size / 2.0;
                pen.write(out, c.encode_utf8(&mut [0; 4]), x, y, size)?;
            }
            return Some(());
        }
        pen.write(out, text, place(width * size), y, size)
    }
}

/// A path that is nearly a circle.
pub(crate) fn circle(x: f64, y: f64, r: f64) -> String {
    ellipse(x, y, r, r)
}

pub(crate) fn ellipse(x: f64, y: f64, rx: f64, ry: f64) -> String {
    const K: f64 = 0.552_285;
    let mut out = format!("{:.3} {y:.3} m ", x + rx);
    for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
        for (along, across) in [(1.0, K), (K, 1.0), (0.0, 1.0)] {
            let px = x + rx * (dx * along - dy * across);
            let py = y + ry * (dy * along + dx * across);
            let _ = write!(out, "{px:.3} {py:.3} ");
        }
        out.push_str("c ");
    }
    out
}

/// The sign of a checked box, by its letter in the font ZapfDingbats.
fn mark(sign: u8, w: f64, h: f64, border: f64) -> String {
    let side = (w.min(h) - 2.0 * border).max(0.0);
    let (x, y) = (w / 2.0, h / 2.0);
    let shape = |points: &[(f64, f64)]| {
        let mut out = String::new();
        for (index, (px, py)) in points.iter().enumerate() {
            let word = if index == 0 { 'm' } else { 'l' };
            let _ = write!(out, "{:.3} {:.3} {word} ", x + px * side, y + py * side);
        }
        out + "h f"
    };
    match sign {
        b'l' => circle(x, y, side * 0.25) + "f",
        b'n' => shape(&[(-0.3, -0.3), (0.3, -0.3), (0.3, 0.3), (-0.3, 0.3)]),
        b'u' => shape(&[(0.0, -0.35), (0.35, 0.0), (0.0, 0.35), (-0.35, 0.0)]),
        b'8' => {
            let (a, b) = (0.35, 0.06);
            shape(&[
                (-a, a - b),
                (-b, 0.0),
                (-a, b - a),
                (b - a, -a),
                (0.0, -b),
                (a - b, -a),
                (a, b - a),
                (b, 0.0),
                (a, a - b),
                (a - b, a),
                (0.0, b),
                (b - a, a),
            ])
        }
        b'H' => {
            let points = (0..10).map(|index| {
                let angle = std::f64::consts::PI * (0.5 + f64::from(index) / 5.0);
                let r = if index % 2 == 0 { 0.4 } else { 0.153 };
                (r * angle.cos(), r * angle.sin())
            });
            shape(&points.collect::<Vec<_>>())
        }
        _ => shape(&[
            (-0.36, 0.0),
            (-0.27, 0.09),
            (-0.1, -0.09),
            (0.27, 0.34),
            (0.36, 0.26),
            (-0.09, -0.3),
        ]),
    }
}
