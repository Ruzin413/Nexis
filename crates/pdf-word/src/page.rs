//! A page as letters, lines, areas and pictures. Everything is in points from
//! the top left corner of the page.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use ed_pdf_read::{Figure, PageParts, Picture, TextPart};
use ed_render::{Item, PathCmd, Point};

use crate::fonts::{Samples, is_formula_font, is_readable, named};
use crate::formulas::Formula;
use crate::styles::is_complex;

/// A line that is thinner than this may be a border or an underline.
const MAX_RULE: f32 = 3.5;

/// A long line may be thicker.
const MAX_THICK: f32 = 8.0;
/// Pages with more squares than this are ruled paper or drawings.
const MAX_SQUARES: usize = 80;
/// Pages with more dots than this are drawings.
const MAX_DOTS: usize = 500;

/// A label of a drawing has at most as many letters.
const MAX_LABEL: usize = 30;

/// Whether what is written in this colour can lie behind other text.
pub fn is_pale(color: u32) -> bool {
    let [_, red, green, blue] = color.to_be_bytes();
    red.min(green).min(blue) >= 0xB0
}

/// How letters look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub family: Arc<str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// 0xRRGGBB
    pub color: u32,
    /// The font of the file is one for formulas.
    pub is_formula: bool,
    /// The font of the file is not there, and this one stands for it.
    pub is_other: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extras {
    pub underline: bool,
    pub strike: bool,
    pub highlight: Option<u32>,
    /// Raised by this many sizes, or lowered.
    pub rise: i8,
    /// Index in the links of the document.
    pub link: Option<u32>,
    /// The number of a footnote: index in the notes of the document.
    pub note: Option<u32>,
    /// How much further apart letters are than usual, in twips.
    pub spacing: i16,
    /// The colour behind light text, which would not show on paper.
    pub behind: Option<u32>,
    /// It is no letter, but holds the place of a formula.
    pub inset: Option<Inset>,
}

/// The picture of a formula in a line of text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inset {
    pub page: u32,
    /// Index in [`Sheet::formulas`].
    pub number: u32,
    pub width: f32,
    pub height: f32,
    /// How far it reaches below the line.
    pub below: f32,
}

impl Inset {
    /// The key of its picture.
    pub fn key(&self) -> String {
        format!("formula-{}-{}", self.page + 1, self.number)
    }
}

/// One glyph with the text it stands for, which may be nothing.
#[derive(Clone, Debug)]
pub struct Letter {
    /// The part of [`Sheet::text`].
    pub text: Range<u32>,
    pub x0: f32,
    pub x1: f32,
    /// Index in [`Sheet::looks`].
    pub look: u16,
    pub extras: Extras,
}

/// Letters that follow one another on a baseline without a large gap.
#[derive(Clone, Debug)]
pub struct Piece {
    pub letters: Vec<Letter>,
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    /// The marked content it is in.
    pub mark: Option<i64>,
    pub is_artifact: bool,
    /// How far it was drawn above or below the line that it is in now, for the
    /// lines below it.
    pub drawn: f32,
    /// Turned clockwise by this many degrees. The places of such letters are
    /// those after turning all back around the corner of the page.
    pub turn: i16,
}

/// Turns a place back by `turn` degrees, or forward if that is below zero.
pub fn turned(x: f32, y: f32, turn: i16) -> (f32, f32) {
    let (sin, cos) = f32::from(turn).to_radians().sin_cos();
    (x * cos + y * sin, y * cos - x * sin)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Area {
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.x0..=self.x1).contains(&x) && (self.y0..=self.y1).contains(&y)
    }

    pub fn join(&self, other: &Area) -> Area {
        Area {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn touches(&self, other: &Area, near: f32) -> bool {
        self.x0 <= other.x1 + near
            && other.x0 <= self.x1 + near
            && self.y0 <= other.y1 + near
            && other.y0 <= self.y1 + near
    }

    fn is_finite(&self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// A straight line along an axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    /// Its place across: y of a horizontal line, x of a vertical one.
    pub at: f32,
    pub from: f32,
    pub to: f32,
    pub width: f32,
    pub color: u32,
}

#[derive(Clone, Debug)]
pub struct Shown {
    pub area: Area,
    /// Key of the picture, or `None` for a drawing of lines and curves.
    pub picture: Option<String>,
    /// Alternative text.
    pub text: String,
    /// A drawing below the text, such as a watermark: the text on it is none
    /// of it.
    pub is_under: bool,
    /// The pictures that stand here side by side, from left to right, if this
    /// is not one alone.
    pub beside: Vec<Shown>,
    /// A drawing below the text with its thin lines and areas too: its words
    /// lie on it as text.
    pub has_all: bool,
}

#[derive(Default)]
pub struct Sheet {
    pub width: f32,
    pub height: f32,
    pub text: String,
    pub looks: Vec<Look>,
    pub pieces: Vec<Piece>,
    pub across: Vec<Rule>,
    pub down: Vec<Rule>,
    pub fills: Vec<(Area, u32)>,
    pub shown: Vec<Shown>,
    /// Text that does not run from left to right.
    pub turned: Vec<Piece>,
    /// The colour of the whole page.
    pub background: Option<u32>,
    /// The text is what a scanner read in the picture of the page.
    pub is_scan: bool,
    /// Words that are parts of drawings now.
    pub drawn_words: usize,
    pub samples: Samples,
    pub pictures: BTreeMap<String, Picture>,
    /// Small round and square areas, which may be bullets, and their signs.
    pub dots: Vec<(Area, char)>,
    /// Small empty squares, which may be boxes to tick.
    pub squares: Vec<Area>,
    /// Figures that came into the file as a whole.
    pub figures: Vec<Area>,
    pub formulas: Vec<Formula>,
    /// The file has a few pages only, where things on a page keep their
    /// places whatever the text does.
    pub is_short: bool,
}

impl Piece {
    pub fn area(&self) -> Area {
        Area {
            x0: self.x0,
            y0: self.y - self.size * 0.8,
            x1: self.x1,
            y1: self.y + self.size * 0.25,
        }
    }
}

impl Sheet {
    pub fn str(&self, letter: &Letter) -> &str {
        &self.text[letter.text.start as usize..letter.text.end as usize]
    }

    /// Whether a letter is a space. One without text has given it to the
    /// first glyph of its syllable, but takes room as before.
    pub fn is_space(&self, letter: &Letter) -> bool {
        let text = self.str(letter);
        !text.is_empty() && text.trim().is_empty()
    }
}

/// Reads a page. `links` are the areas of its links with their numbers and
/// `families` the fonts that the app has.
pub fn read(
    parts: PageParts,
    links: &[(Area, u32)],
    boxes: &[(Area, bool)],
    families: &[String],
    is_short: bool,
) -> Sheet {
    let mut sheet = Sheet {
        is_short,
        width: parts.view.width,
        height: parts.view.height,
        ..Sheet::default()
    };
    sheet.read_items(&parts.view.list.items, None);
    sheet.pictures = parts.view.pictures;
    let shows = |part: &&TextPart| !part.run.invisible && !part.run.text.trim().is_empty();
    // Text that nobody sees is what a scanner read in the picture of a page.
    let is_scan = parts.text.iter().filter(shows).count() == 0;
    sheet.is_scan = is_scan;
    let mut reader = PieceReader {
        looks: HashMap::new(),
        names: HashMap::new(),
        seen: HashSet::new(),
        doubled: HashMap::new(),
        families,
        open: None,
    };
    for part in &parts.text {
        if part.run.invisible == is_scan {
            reader.read(part, &mut sheet);
        }
    }
    reader.close(&mut sheet);
    for (look, count) in reader.doubled {
        let letters = sheet.pieces.iter().flat_map(|piece| &piece.letters);
        let own = letters.filter(|letter| letter.look == look).count();
        if let Some(look) = sheet
            .looks
            .get_mut(usize::from(look))
            .filter(|_| count * 2 >= own)
        {
            look.bold = true;
        }
    }
    sheet.add_figures(&parts.figures);
    sheet.add_bullets();
    sheet.add_check_boxes(boxes);
    crate::formulas::take(&mut sheet);
    sheet.add_extras(links);
    sheet.group_drawings();
    sheet.lift_stamps();
    sheet
}

/// A font of the file under the name that it gets.
#[derive(Clone)]
struct Known {
    family: Arc<str>,
    bold: bool,
    italic: bool,
    is_other: bool,
    is_formula: bool,
}

struct PieceReader<'a> {
    looks: HashMap<(usize, u32, u32, bool, bool), u16>,
    names: HashMap<String, Known>,
    /// Letters by place: bold text is sometimes drawn twice.
    seen: HashSet<(i32, i32, u64)>,
    /// How many letters of a look were.
    doubled: HashMap<u16, usize>,
    families: &'a [String],
    open: Option<Piece>,
}

impl PieceReader<'_> {
    fn look(&mut self, part: &TextPart, sheet: &mut Sheet) -> u16 {
        // Word writes 11.04 for 11.
        let size = ((part.run.size as f32) * 2.0).round() / 2.0;
        let size = size.clamp(1.0, 1000.0);
        let color = part.color;
        let color = u32::from_be_bytes([0, color[0], color[1], color[2]]);
        let key = (
            Arc::as_ptr(&part.font) as usize,
            size.to_bits(),
            color,
            part.made_bold,
            part.made_italic,
        );
        if let Some(&look) = self.looks.get(&key) {
            return look;
        }
        let known = self
            .names
            .entry(part.font.base_font.clone())
            .or_insert_with(|| {
                let named = named(&part.font, self.families);
                Known {
                    family: named.family.into(),
                    bold: named.bold,
                    italic: named.italic,
                    is_other: named.is_other,
                    is_formula: is_formula_font(&part.font.base_font),
                }
            });
        let look = Look {
            family: known.family.clone(),
            size,
            bold: known.bold || part.made_bold,
            italic: known.italic || part.made_italic,
            color,
            is_formula: known.is_formula,
            is_other: known.is_other,
        };
        let known = sheet.looks.iter().position(|known| *known == look);
        let index = known.unwrap_or(sheet.looks.len());
        let Ok(number) = u16::try_from(index) else {
            return 0;
        };
        if index == sheet.looks.len() {
            sheet.looks.push(look);
        }
        self.looks.insert(key, number);
        number
    }

    fn close(&mut self, sheet: &mut Sheet) {
        let Some(mut piece) = self.open.take() else {
            return;
        };
        // Spaces at the ends say nothing about where the text is.
        let is_blank = |letter: &Letter| sheet.is_space(letter);
        while piece.letters.last().is_some_and(is_blank) {
            piece.letters.pop();
        }
        let blanks = piece.letters.iter().take_while(|l| is_blank(l)).count();
        piece.letters.drain(..blanks);
        if piece.letters.is_empty() {
            return;
        }
        if let Some(spacing) = letter_spacing(sheet, &piece) {
            for letter in &mut piece.letters {
                letter.extras.spacing = spacing;
            }
        }
        let ends = |f: fn(f32, f32) -> f32, from: f32| {
            let places = piece.letters.iter().flat_map(|l| [l.x0, l.x1]);
            places.fold(from, f)
        };
        (piece.x0, piece.x1) = (ends(f32::min, f32::MAX), ends(f32::max, f32::MIN));
        if piece.turn == 0 {
            sheet.pieces.push(piece);
        } else {
            sheet.turned.push(piece);
        }
    }

    fn read(&mut self, part: &TextPart, sheet: &mut Sheet) {
        let look = self.look(part, sheet);
        let size = sheet.looks.get(usize::from(look)).map_or(10.0, |l| l.size);
        let is_other = sheet
            .looks
            .get(usize::from(look))
            .is_some_and(|l| l.is_other);
        for glyph in &part.run.glyphs {
            let text = &part.run.text[glyph.text.clone()];
            let [x0, y0] = glyph.start.map(|v| v as f32);
            let [x1, y1] = glyph.end.map(|v| v as f32);
            let far = (sheet.width + sheet.height) * 2.0 + 100.0;
            if ![x0, y0, x1, y1].iter().all(|v| v.abs() < far) {
                continue;
            }
            // A glyph without a width stands as the others do.
            let turn = if (x1 - x0).hypot(y1 - y0) > size * 0.02 {
                let turn = (y1 - y0).atan2(x1 - x0).to_degrees().round() as i16;
                if (-1..=1).contains(&turn) { 0 } else { turn }
            } else {
                self.open.as_ref().map_or(0, |open| open.turn)
            };
            let ((x0, y0), (x1, _)) = if turn == 0 {
                ((x0, y0), (x1, y1))
            } else {
                (turned(x0, y0, turn), turned(x1, y1, turn))
            };
            let (left, right) = (x0.min(x1), x0.max(x1));
            if !text.trim().is_empty()
                && !self.is_new(text, left, y0 + f32::from(turn) * 1e4, size, look)
            {
                continue;
            }
            // A name that the file gives to an icon says nothing of a width.
            let is_letter = text.chars().count() < 4 && !text.chars().any(is_complex);
            if is_other && is_letter && !text.trim().is_empty() {
                let own = &sheet.looks[usize::from(look)];
                sheet.samples.add(own, right - left, text);
            }
            // Fonts of Devanagari move signs up and down: they stay with
            // the letter that they were written after.
            if let Some(open) = &mut self.open
                && open.turn == turn
                && (open.y - y0).abs() >= 0.01 * size
                && (open.y - y0).abs() < size
                && (text.chars().all(is_sign)
                    || right - left < 0.01 && (open.y - y0).abs() < size * 0.2)
            {
                let last = open.letters.last().map_or(open.x0, |l| l.x1);
                if (left - last).abs() < size * 1.5 {
                    if !text.is_empty() {
                        let from = sheet.text.len() as u32;
                        sheet.text.push_str(text);
                        open.letters.push(Letter {
                            text: from..sheet.text.len() as u32,
                            x0: last,
                            x1: last,
                            look,
                            extras: Extras::default(),
                        });
                    }
                    continue;
                }
            }
            if let Some(open) = &self.open {
                let last = open.letters.last().map_or(open.x0, |l| l.x1);
                let same_line = (open.y - y0).abs() < 0.01 * size.max(open.size)
                    && (open.size - size).abs() < 0.3 * size.max(open.size)
                    && open.mark == part.mark
                    && open.is_artifact == part.is_artifact
                    && open.turn == turn;
                let gap = left - last;
                if !same_line || gap > size || gap < -size * 1.5 {
                    self.close(sheet);
                }
            }
            let from = sheet.text.len() as u32;
            for c in text.chars() {
                sheet.text.push(plain_char(c));
            }
            let letter = Letter {
                text: from..sheet.text.len() as u32,
                x0: left,
                x1: right,
                look,
                extras: Extras::default(),
            };
            let piece = self.open.get_or_insert_with(|| Piece {
                letters: Vec::new(),
                x0: left,
                x1: right,
                y: y0,
                size,
                mark: part.mark,
                is_artifact: part.is_artifact,
                turn,
                drawn: 0.0,
            });
            piece.size = piece.size.max(size);
            piece.letters.push(letter);
        }
    }

    /// Whether a letter was not drawn before. Some programs make large text
    /// bold by drawing it again a little to the right.
    fn is_new(&mut self, text: &str, x: f32, y: f32, size: f32, look: u16) -> bool {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(text);
        let (x, y) = ((x * 4.0) as i32, (y * 4.0) as i32);
        if size >= 12.0 {
            let far = (size * 0.12).min(8.0) as i32;
            if (1..=far).any(|dx| self.seen.contains(&(x - dx, y, hash))) {
                *self.doubled.entry(look).or_default() += 1;
                return false;
            }
        }
        self.seen.insert((x, y, hash))
    }
}

/// The room that is added between all letters of a text, in twips.
fn letter_spacing(sheet: &Sheet, piece: &Piece) -> Option<i16> {
    let is_plain = |letter: &Letter| {
        let text = sheet.str(letter);
        !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() && !is_complex(c))
    };
    let pairs = piece.letters.windows(2);
    let pairs = pairs.filter(|pair| is_plain(&pair[0]) && is_plain(&pair[1]));
    let mut gaps: Vec<f32> = pairs.map(|pair| pair[1].x0 - pair[0].x1).collect();
    if gaps.len() < 5 {
        return None;
    }
    gaps.sort_by(f32::total_cmp);
    let middle = gaps[gaps.len() / 2];
    let near = gaps.iter().filter(|gap| (**gap - middle).abs() < 0.15);
    let is_even = near.count() * 5 >= gaps.len() * 4;
    let is_likely = (0.2..piece.size * 0.8).contains(&middle.abs());
    // In steps of a tenth of a point.
    (is_even && is_likely).then(|| (middle * 10.0).round() as i16 * 2)
}

/// Whether it is written above, below or beside a letter.
fn is_sign(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}'
        | '\u{93E}'..='\u{94F}' | '\u{951}'..='\u{957}' | '\u{962}' | '\u{963}')
}

/// Spaces of all kinds become plain ones, except the one that does not break,
/// and what a document cannot hold is replaced.
fn plain_char(c: char) -> char {
    match c {
        '\u{A0}' => c,
        c if c.is_whitespace() || c == '\0' => ' ',
        c if !ed_model::doc::allowed_char(c) || c == ed_model::doc::OBJECT => '\u{FFFD}',
        c => c,
    }
}

impl Sheet {
    fn read_items(&mut self, items: &[Item], clip: Option<Area>) {
        for item in items {
            match item {
                Item::Rect { rect, color } => {
                    let area = Area {
                        x0: rect.x,
                        y0: rect.y,
                        x1: rect.x + rect.w,
                        y1: rect.y + rect.h,
                    };
                    self.add_area(area, color.0 >> 8);
                }
                Item::Line {
                    from,
                    to,
                    width,
                    color,
                } => self.add_line(*from, *to, *width, color.0 >> 8),
                Item::Path {
                    cmds,
                    color,
                    stroke,
                } => self.add_path(cmds, color.0 >> 8, *stroke),
                Item::Image { rect, media } => {
                    let area = Area {
                        x0: rect.x,
                        y0: rect.y,
                        x1: rect.x + rect.w,
                        y1: rect.y + rect.h,
                    };
                    self.add_picture(area, Some(media), clip);
                }
                Item::ClippedImage { clip, .. } => {
                    // What is cut off cannot be shown by the picture alone.
                    let area = Area {
                        x0: clip.x,
                        y0: clip.y,
                        x1: clip.x + clip.w,
                        y1: clip.y + clip.h,
                    };
                    self.add_picture(area, None, None);
                }
                Item::Picture { map, .. } => {
                    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
                    let points = corners.map(|(x, y)| map.apply(Point::new(x, y)));
                    if let Some(area) = around(points.into_iter()) {
                        self.add_picture(area, None, clip);
                    }
                }
                Item::Layer(layer) => {
                    let own = layer.clip.as_ref().and_then(|cmds| around(points(cmds)));
                    self.read_items(&layer.items, own.or(clip));
                }
                Item::Gradient { .. } => {
                    let plain = item.plain();
                    if !plain
                        .iter()
                        .any(|item| matches!(item, Item::Gradient { .. }))
                    {
                        self.read_items(&plain, clip);
                    }
                }
                Item::Glyphs { .. } | Item::Rotated { .. } => {}
            }
        }
    }

    fn add_picture(&mut self, area: Area, key: Option<&String>, clip: Option<Area>) {
        let cut = clip.is_some_and(|c| {
            c.x0 > area.x0 + 1.0
                || c.y0 > area.y0 + 1.0
                || c.x1 < area.x1 - 1.0
                || c.y1 < area.y1 - 1.0
        });
        let area = match clip {
            Some(c) if cut => Area {
                x0: area.x0.max(c.x0),
                y0: area.y0.max(c.y0),
                x1: area.x1.min(c.x1),
                y1: area.y1.min(c.y1),
            },
            _ => area,
        };
        if area.is_finite() && area.width() >= 2.0 && area.height() >= 2.0 {
            self.shown.push(Shown {
                area,
                picture: key.filter(|_| !cut).cloned(),
                text: String::new(),
                is_under: false,
                beside: Vec::new(),
                has_all: false,
            });
        }
    }

    fn add_area(&mut self, area: Area, color: u32) {
        if !area.is_finite() {
            return;
        }
        let (w, h) = (area.width(), area.height());
        if is_dot(area) {
            self.dots.push((area, '▪'));
        } else if h <= MAX_RULE && w > h || h <= MAX_THICK && w > h * 20.0 {
            self.across.push(Rule {
                at: (area.y0 + area.y1) / 2.0,
                from: area.x0,
                to: area.x1,
                width: h,
                color,
            });
        } else if w <= MAX_RULE && h > w {
            self.down.push(Rule {
                at: (area.x0 + area.x1) / 2.0,
                from: area.y0,
                to: area.y1,
                width: w,
                color,
            });
        } else if w > MAX_RULE && h > MAX_RULE {
            if w < self.width * 0.97 || h < self.height * 0.97 {
                self.fills.push((area, color));
            } else {
                // What lay below it is hidden.
                self.background = Some(color).filter(|color| *color != 0xFF_FFFF);
                self.fills.clear();
            }
        }
    }

    fn add_line(&mut self, a: Point, b: Point, width: f32, color: u32) {
        let half = width / 2.0;
        let area = Area {
            x0: a.x.min(b.x),
            y0: a.y.min(b.y),
            x1: a.x.max(b.x),
            y1: a.y.max(b.y),
        };
        if area.height() < 0.5 && width <= MAX_RULE {
            let (y0, y1) = (area.y0 - half, area.y0 + half);
            self.add_area(Area { y0, y1, ..area }, color);
        } else if area.width() < 0.5 && width <= MAX_RULE {
            let (x0, x1) = (area.x0 - half, area.x0 + half);
            self.add_area(Area { x0, x1, ..area }, color);
        } else {
            self.add_picture(area, None, None);
        }
    }

    fn add_path(&mut self, cmds: &[PathCmd], color: u32, stroke: Option<f32>) {
        let mut corners: Vec<(Point, Point)> = Vec::new();
        let mut is_plain = true;
        let (mut start, mut at) = (Point::default(), Point::default());
        for cmd in cmds {
            let to = match *cmd {
                PathCmd::MoveTo(p) => {
                    (start, at) = (p, p);
                    continue;
                }
                PathCmd::LineTo(p) => p,
                PathCmd::Close => start,
                PathCmd::QuadTo(..) | PathCmd::CubicTo(..) => {
                    is_plain = false;
                    break;
                }
            };
            if (to.x - at.x).abs() > 0.3 && (to.y - at.y).abs() > 0.3 {
                is_plain = false;
                break;
            }
            if (to.x - at.x).abs() + (to.y - at.y).abs() > 0.01 {
                corners.push((at, to));
            }
            at = to;
        }
        let area = around(points(cmds));
        match (stroke, is_plain, area) {
            (Some(width), true, _) => {
                if let Some(area) = area.filter(|area| is_tick_box(*area)) {
                    self.squares.push(area);
                }
                for (a, b) in corners {
                    if (a.x - b.x).abs() + (a.y - b.y).abs() > 0.01 {
                        self.add_line(a, b, width, color);
                    }
                }
            }
            (None, true, Some(area)) if corners.len() <= 5 => self.add_area(area, color),
            // A line with square or slanted ends, or one of short dashes.
            (None, _, Some(area)) if is_thin(area) => {
                for part in thin_parts(cmds, area) {
                    self.add_area(part, color);
                }
            }
            (None, true, Some(_)) if rectangles(cmds).is_some() => {
                for area in rectangles(cmds).unwrap_or_default() {
                    self.add_area(area, color);
                }
            }
            (None, true, Some(outer)) if frame_inside(cmds, outer).is_some() => {
                let inner = frame_inside(cmds, outer).unwrap_or(outer);
                if is_tick_box(outer) {
                    self.squares.push(outer);
                }
                let (x0, x1) = (outer.x0, outer.x1);
                let (y0, y1) = (outer.y0, outer.y1);
                for side in [
                    Area {
                        y1: inner.y0,
                        ..outer
                    },
                    Area {
                        y0: inner.y1,
                        ..outer
                    },
                    Area {
                        x0,
                        x1: inner.x0,
                        y0,
                        y1,
                    },
                    Area {
                        x0: inner.x1,
                        x1,
                        y0,
                        y1,
                    },
                ] {
                    self.add_area(side, color);
                }
            }
            (_, false, Some(area)) if is_dot(area) => {
                self.dots
                    .push((area, if stroke.is_some() { '◦' } else { '•' }));
            }
            (_, _, Some(area)) => {
                // The thinnest ones are ornaments of lines.
                let width = stroke.unwrap_or(0.0).max(0.5);
                let area = Area {
                    x1: area.x1.max(area.x0 + width),
                    y1: area.y1.max(area.y0 + width),
                    ..area
                };
                if area.is_finite() {
                    self.shown.push(Shown {
                        area,
                        picture: None,
                        text: String::new(),
                        is_under: false,
                        beside: Vec::new(),
                        has_all: false,
                    });
                }
            }
            _ => {}
        }
    }

    /// Some programs draw the bullets of lists: a dot before the start of a
    /// text becomes a letter, all others are parts of drawings.
    fn add_bullets(&mut self) {
        let dots = std::mem::take(&mut self.dots);
        let is_many = dots.len() > MAX_DOTS;
        for (area, sign) in dots {
            let middle = (area.y0 + area.y1) / 2.0;
            let next = self.pieces.iter().filter(|piece| {
                (piece.y - piece.size * 0.75..piece.y).contains(&middle)
                    && piece.x1 > area.x0
                    && area.height() < piece.size * 0.75
            });
            let next = next.min_by(|a, b| a.x0.total_cmp(&b.x0));
            let next = next.filter(|piece| (1.0..36.0).contains(&(piece.x0 - area.x1)));
            let (Some(next), false) = (next, is_many) else {
                self.shown.push(Shown {
                    area,
                    picture: None,
                    text: String::new(),
                    is_under: false,
                    beside: Vec::new(),
                    has_all: false,
                });
                continue;
            };
            let from = self.text.len() as u32;
            self.text.push(sign);
            let letter = Letter {
                text: from..self.text.len() as u32,
                x0: area.x0,
                x1: area.x1,
                look: next.letters[0].look,
                extras: Extras::default(),
            };
            let piece = Piece {
                letters: vec![letter],
                x0: area.x0,
                x1: area.x1,
                ..next.clone()
            };
            self.pieces.push(piece);
        }
    }

    /// Boxes to tick become signs in the text next to them. `boxes` are the
    /// fields of a form with their state.
    fn add_check_boxes(&mut self, boxes: &[(Area, bool)]) {
        let mut all: Vec<(Area, bool)> = boxes.to_vec();
        for square in std::mem::take(&mut self.squares) {
            if !all.iter().any(|known| known.0.touches(&square, -1.0)) {
                all.push((square, false));
            }
        }
        if all.len() > MAX_SQUARES + boxes.len() {
            return;
        }
        for (area, is_ticked) in all {
            let (x, y) = ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
            let place = |piece: &Piece| ((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
            let inside = self.pieces.iter().position(|piece| {
                let (px, py) = place(piece);
                area.contains(px, py)
            });
            // What a form shows in its box is the tick; other letters stay.
            if let Some(inside) = inside {
                let is_mark = self.pieces[inside].letters.len() == 1;
                if !is_mark || !boxes.iter().any(|own| own.0 == area) {
                    continue;
                }
                self.pieces.remove(inside);
            }
            let next = self
                .pieces
                .iter()
                .filter(|piece| (place(piece).1 - y).abs() < piece.size.max(area.height()) * 0.6);
            let next = next.min_by(|a, b| {
                let far = |piece: &Piece| {
                    // The text of a box mostly stands behind it, and always
                    // at its height.
                    let beside = if piece.x0 >= x {
                        piece.x0 - x
                    } else {
                        (x - piece.x1).max(0.0) * 3.0
                    };
                    beside + (place(piece).1 - y).abs() * 20.0
                };
                far(a).total_cmp(&far(b))
            });
            let size = (area.height() * 2.4).round() / 2.0;
            let look = Look {
                family: "Segoe UI Symbol".into(),
                size: size.clamp(5.0, 18.0),
                bold: false,
                italic: false,
                color: 0,
                is_formula: false,
                is_other: false,
            };
            let known = self.looks.iter().position(|own| *own == look);
            let index = known.unwrap_or(self.looks.len());
            let Ok(number) = u16::try_from(index) else {
                return;
            };
            if index == self.looks.len() {
                self.looks.push(look);
            }
            let from = self.text.len() as u32;
            self.text.push(if is_ticked { '☒' } else { '☐' });
            let piece = Piece {
                letters: vec![Letter {
                    text: from..self.text.len() as u32,
                    x0: area.x0,
                    x1: area.x1,
                    look: number,
                    extras: Extras::default(),
                }],
                x0: area.x0,
                x1: area.x1,
                y: next.map_or(area.y1 - 1.0, |piece| piece.y),
                size: next.map_or(size, |piece| piece.size),
                mark: next.and_then(|piece| piece.mark),
                is_artifact: false,
                turn: 0,
                drawn: 0.0,
            };
            self.pieces.push(piece);
            let is_own = |x: f32, y: f32| {
                (area.x0 - 1.0..=area.x1 + 1.0).contains(&x)
                    && (area.y0 - 1.0..=area.y1 + 1.0).contains(&y)
            };
            let is_short = |rule: &Rule| rule.to - rule.from < area.width() + 2.0;
            self.across
                .retain(|rule| !(is_short(rule) && is_own((rule.from + rule.to) / 2.0, rule.at)));
            self.down
                .retain(|rule| !(is_short(rule) && is_own(rule.at, (rule.from + rule.to) / 2.0)));
        }
    }

    /// Drawings that tables or many lines of text go over.
    ///
    /// A few shapes around words are no drawing with labels either, but a box
    /// or a card. `shapes` are the middles of all that is drawn. The labels of
    /// a chart keep their places on the page, and small frames around a word
    /// are left out, for the word does not stay in them.
    fn split_under(
        &mut self,
        groups: &mut Vec<Area>,
        grids: &[crate::grid::Grid],
        shapes: &[(f32, f32)],
        charts: &mut Vec<Area>,
    ) -> Vec<Area> {
        let mut frames: Vec<Area> = Vec::new();
        let is_light = |piece: &Piece| {
            let look = self.looks.get(usize::from(piece.letters[0].look));
            look.is_some_and(|look| !is_readable(look.color, 0xFF_FFFF))
        };
        let mut is_under = |area: &Area| {
            let (mut beyond, mut in_table, mut inside, mut long) = (0, 0, 0, 0);
            let mut has_light = false;
            for piece in &self.pieces {
                let (x, y) = ((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
                if !area.contains(x, y) {
                    continue;
                }
                inside += piece.letters.len();
                has_light |= is_light(piece);
                long += usize::from(piece.letters.len() > 25);
                let goes_out = piece.x0 < area.x0 - 6.0 || piece.x1 > area.x1 + 6.0;
                beyond += usize::from(goes_out && piece.letters.len() > 20);
                // Boxes in a drawing may look like a table, but end with it.
                in_table += usize::from(grids.iter().any(|grid| {
                    let own = grid.area();
                    own.contains(x, y)
                        && (own.width() > area.width() + 8.0 || own.height() > area.height() * 1.5)
                }));
            }
            let fills = self.fills.iter().filter(|fill| fill.1 != 0xFF_FFFF);
            let fills = fills.map(|(own, _)| ((own.x0 + own.x1) / 2.0, (own.y0 + own.y1) / 2.0));
            let shapes = shapes.iter().copied().chain(fills);
            let count = shapes.filter(|own| area.contains(own.0, own.1)).count();
            let is_card = count <= 6 && inside >= 8
                || inside >= count * 12 && inside >= 20
                || long >= 3 && inside >= count * 6;
            let is_ground = beyond >= 3 || in_table >= 3 || inside > 350;
            let is_chart = is_card && !is_ground && count > 6 && long < 3;
            if is_chart && !self.is_short {
                // Its words are labels, and stay in the picture.
                return false;
            }
            if is_chart {
                charts.push(*area);
            } else if is_card && !is_ground && count <= 6 && area.height() < 45.0 && !has_light {
                frames.push(*area);
            }
            is_ground || is_card
        };
        let (mut under, rest): (Vec<Area>, Vec<Area>) =
            groups.drain(..).partition(|area| is_under(area));
        *groups = rest;
        under.retain(|area| !frames.contains(area) && !charts.contains(area));
        under
    }

    /// Finds underlines, lines through text, marker colours and links.
    fn add_extras(&mut self, links: &[(Area, u32)]) {
        self.mark_small_raised();
        let mut order: Vec<usize> = (0..self.pieces.len()).collect();
        order.sort_by(|a, b| self.pieces[*a].y.total_cmp(&self.pieces[*b].y));
        let ys: Vec<f32> = order.iter().map(|&i| self.pieces[i].y).collect();
        let largest = self.pieces.iter().map(|p| p.size).fold(0.0, f32::max);
        let near = |from: f32, to: f32| {
            let first = ys.partition_point(|y| *y < from);
            let last = ys.partition_point(|y| *y <= to);
            first..last.max(first)
        };

        // The pieces that a line belongs to: it is under them and nothing
        // else, for borders go on beside the text.
        let pieces = &self.pieces;
        let owners = |rule: &Rule| -> Vec<(usize, bool)> {
            let mut found = Vec::new();
            for at in near(rule.at - largest * 0.3, rule.at + largest * 0.6) {
                let index = order[at];
                let piece = &pieces[index];
                let size = if piece.drawn == 0.0 {
                    piece.size
                } else {
                    piece.size * 0.7
                };
                let below = (rule.at - piece.y - piece.drawn) / size;
                let kind = match below {
                    0.02..=0.28 => true,
                    -0.45..=-0.12 => false,
                    _ => continue,
                };
                if piece.x1 > rule.from + 0.5 && piece.x0 < rule.to - 0.5 {
                    found.push((index, kind));
                }
            }
            let from = found.iter().map(|f| pieces[f.0].x0);
            let to = found.iter().map(|f| pieces[f.0].x1);
            let room = found.first().map_or(0.0, |f| pieces[f.0].size * 0.6);
            let is_own = from.fold(f32::MAX, f32::min) <= rule.from + room
                && to.fold(f32::MIN, f32::max) >= rule.to - room;
            if is_own { found } else { Vec::new() }
        };
        let mut rules = std::mem::take(&mut self.across);
        rules.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.from.total_cmp(&b.from)));
        let mut owned: Vec<(Rule, Vec<(usize, bool)>)> = Vec::new();
        let mut others = Vec::new();
        // Browsers leave gaps in a line where letters reach below it.
        let goes_on = |a: &Rule, b: &Rule| {
            (a.at - b.at).abs() < 0.1 && a.color == b.color && b.from - a.to < largest
        };
        for group in rules.chunk_by(goes_on) {
            let whole = Rule {
                to: group.iter().map(|rule| rule.to).fold(f32::MIN, f32::max),
                ..group[0]
            };
            let found = owners(&whole);
            if !found.is_empty() {
                owned.push((whole, found));
                continue;
            }
            for rule in group {
                let found = owners(rule);
                if found.is_empty() {
                    others.push(*rule);
                } else {
                    owned.push((*rule, found));
                }
            }
        }
        self.across = others;
        for (rule, found) in owned {
            for (index, is_underline) in found {
                for letter in &mut self.pieces[index].letters {
                    let middle = (letter.x0 + letter.x1) / 2.0;
                    if (rule.from..=rule.to).contains(&middle) {
                        if is_underline {
                            letter.extras.underline = true;
                        } else {
                            letter.extras.strike = true;
                        }
                    }
                }
            }
        }

        for (area, color) in std::mem::take(&mut self.fills) {
            let mut found = Vec::new();
            if crate::fonts::highlight(color).is_some() {
                let inside = near(area.y0, area.y1).map(|at| order[at]);
                // As high as its line, and as wide as the text.
                found.extend(inside.filter(|&index| {
                    let piece = &self.pieces[index];
                    (0.7..3.2).contains(&(area.height() / piece.size))
                        && piece.x1 > area.x0
                        && piece.x0 < area.x1
                }));
            }
            let from = found.iter().map(|&index| self.pieces[index].x0);
            let to = found.iter().map(|&index| self.pieces[index].x1);
            let room = found.first().map_or(0.0, |&index| self.pieces[index].size);
            let is_marker = !found.is_empty()
                && from.fold(f32::MAX, f32::min) <= area.x0 + room
                && to.fold(f32::MIN, f32::max) >= area.x1 - room;
            if !is_marker {
                self.fills.push((area, color));
                continue;
            }
            for index in found {
                for letter in &mut self.pieces[index].letters {
                    let middle = (letter.x0 + letter.x1) / 2.0;
                    if (area.x0..=area.x1).contains(&middle) {
                        letter.extras.highlight = Some(color);
                    }
                }
            }
        }

        // White text shows only on what is behind it.
        for piece in &mut self.pieces {
            let (x, y) = ((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
            let looks = &self.looks;
            let is_light = |letter: &Letter| {
                let color = looks[usize::from(letter.look)].color;
                !is_readable(color, 0xFF_FFFF)
            };
            if !piece.letters.iter().any(is_light) {
                continue;
            }
            let own = self.fills.iter().rev().find(|fill| fill.0.contains(x, y));
            let behind = own.map(|fill| fill.1).or(self.background);
            for letter in &mut piece.letters {
                if is_light(letter) {
                    letter.extras.behind = behind.filter(|color| *color != 0xFF_FFFF);
                }
            }
        }

        for (area, link) in links {
            for at in near(area.y0, area.y1) {
                for letter in &mut self.pieces[order[at]].letters {
                    let middle = (letter.x0 + letter.x1) / 2.0;
                    if (area.x0..=area.x1).contains(&middle) {
                        letter.extras.link = Some(*link);
                    }
                }
            }
        }
    }

    /// Small letters beside larger ones and off their line.
    fn mark_small_raised(&mut self) {
        // By rows, so that only what is near is compared.
        let mut rows: HashMap<i32, Vec<usize>> = HashMap::new();
        for (index, piece) in self.pieces.iter().enumerate() {
            rows.entry((piece.y / 8.0) as i32).or_default().push(index);
        }
        let mut found = Vec::new();
        for (index, small) in self.pieces.iter().enumerate() {
            if small.letters.len() > 12 {
                continue;
            }
            let row = (small.y / 8.0) as i32;
            let around = (row - 1..=row + 1).filter_map(|row| rows.get(&row));
            let larger = around.flatten().take(400).find(|&&other| {
                let large = &self.pieces[other];
                let rise = large.y - small.y;
                small.size < large.size * 0.85
                    && (rise > large.size * 0.08 || rise < -large.size * 0.04)
                    && rise < large.size * 0.6
                    && rise > -large.size * 0.3
                    && (small.x0 - large.x1).abs().min((large.x0 - small.x1).abs())
                        < large.size * 0.8
            });
            if let Some(&larger) = larger {
                let large = &self.pieces[larger];
                found.push((index, large.y, large.size, large.y > small.y));
            }
        }
        // Several beside one another: only the first stands at a larger one.
        let mut at = 0;
        while at < found.len() {
            let (index, y, size, is_raised) = found[at];
            at += 1;
            let known = &self.pieces[index];
            let row = (known.y / 8.0) as i32;
            let around = (row - 1..=row + 1).filter_map(|row| rows.get(&row));
            let next = around.flatten().take(400).copied().filter(|&other| {
                let own = &self.pieces[other];
                let gap = (own.x0 - known.x1).max(known.x0 - own.x1);
                other != index
                    && (own.y - known.y).abs() < 0.3
                    && (own.size - known.size).abs() < 0.6
                    && gap < known.size * 0.6
                    && own.letters.len() <= 12
            });
            let next: Vec<usize> = next.collect();
            for other in next {
                if !found.iter().any(|own| own.0 == other) {
                    found.push((other, y, size, is_raised));
                }
            }
        }
        for (index, y, size, is_raised) in found {
            let piece = &mut self.pieces[index];
            (piece.drawn, piece.y, piece.size) = (piece.y - y, y, size);
            for letter in &mut piece.letters {
                letter.extras.rise = if is_raised { 1 } else { -1 };
            }
        }
    }

    /// Keeps the parts of a page that are figures: they have many lines and
    /// no long texts.
    fn add_figures(&mut self, figures: &[Figure]) {
        let page = self.width * self.height;
        for figure in figures {
            let [x0, y0, x1, y1] = figure.area.map(|v| v as f32);
            let area = Area {
                x0: x0.max(0.0),
                y0: y0.max(0.0),
                x1: x1.min(self.width),
                y1: y1.min(self.height),
            };
            let is_small = area.width().min(area.height()) < 24.0;
            if figure.drawn < 8 || is_small || area.width() * area.height() > page * 0.6 {
                continue;
            }
            let inside = self.pieces.iter().filter(|piece| {
                area.contains((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3)
            });
            let long = inside.filter(|piece| piece.letters.len() > 30);
            if long.count() < 4 {
                self.figures.push(area);
            }
        }
    }

    /// Large pale words over other text, such as DRAFT, are no part of it.
    fn lift_stamps(&mut self) {
        let is_stamp = |piece: &Piece| {
            let look = self.looks.get(usize::from(piece.letters[0].look));
            let is_pale = look.is_some_and(|look| look.size >= 36.0 && is_pale(look.color));
            let own = Area {
                y0: piece.y - piece.size * 0.7,
                y1: piece.y,
                ..piece.area()
            };
            let others = self.pieces.iter().filter(|other| {
                other.size < piece.size * 0.6
                    && own.contains((other.x0 + other.x1) / 2.0, other.y - other.size * 0.3)
            });
            is_pale && others.take(2).count() == 2
        };
        let stamps: Vec<bool> = self.pieces.iter().map(is_stamp).collect();
        let mut stamps = stamps.into_iter();
        let mut lifted: Vec<Piece> = self
            .pieces
            .extract_if(.., |_| stamps.next().unwrap_or(false))
            .collect();
        self.turned.append(&mut lifted);
    }

    /// Whether a drawing has a few short texts in it or at its sides, and no
    /// long ones.
    fn has_labels(&self, area: &Area) -> bool {
        let own = self.pieces.iter();
        let own = own.filter(|piece| area.touches(&piece.area(), 4.0));
        let lengths: Vec<usize> = own.map(|piece| piece.letters.len()).collect();
        (1..=40).contains(&lengths.len()) && lengths.iter().all(|length| *length <= MAX_LABEL)
    }

    /// Joins drawings that lie together, with what is in them.
    fn group_drawings(&mut self) {
        let grids = if self.shown.is_empty() {
            Vec::new()
        } else {
            crate::grid::find(self)
        };
        let shown = std::mem::take(&mut self.shown);
        let (mut drawings, mut pictures): (Vec<Shown>, Vec<Shown>) =
            shown.into_iter().partition(|s| s.picture.is_none());
        let middle = |own: &Shown| {
            let area = own.area;
            ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0)
        };
        let shapes: Vec<(f32, f32)> = drawings.iter().map(middle).collect();
        // Many small parts would take long to compare: join them by squares.
        if drawings.len() > 500 {
            let mut squares: HashMap<(i32, i32), Area> = HashMap::new();
            for drawing in drawings.drain(..) {
                let a = drawing.area;
                let key = ((a.x0 / 50.0) as i32, (a.y0 / 50.0) as i32);
                let square = squares.entry(key).or_insert(a);
                *square = square.join(&a);
            }
            let areas = squares.into_values();
            drawings = areas
                .map(|area| Shown {
                    area,
                    picture: None,
                    text: String::new(),
                    is_under: false,
                    beside: Vec::new(),
                    has_all: false,
                })
                .collect();
        }
        let mut groups: Vec<Area> = Vec::new();
        for drawing in drawings {
            let mut area = drawing.area;
            loop {
                let before = groups.len();
                groups.retain(|group| {
                    let touches = group.touches(&area, 6.0);
                    if touches {
                        area = area.join(group);
                    }
                    !touches
                });
                if groups.len() == before {
                    break;
                }
            }
            groups.push(area);
        }
        groups.retain(|area| area.width().min(area.height()) >= 8.0);
        groups.retain(|area| area.width() * area.height() < self.width * self.height * 0.8);
        let mut charts = Vec::new();
        let under = self.split_under(&mut groups, &grids, &shapes, &mut charts);
        for figure in std::mem::take(&mut self.figures) {
            groups.retain(|area| {
                let (x, y) = ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
                !figure.contains(x, y)
            });
            groups.push(figure);
        }
        // Lines and areas that touch a drawing are part of it.
        for area in &mut groups {
            for _ in 0..4 {
                let before = *area;
                let of = |rule: &Rule, is_down: bool| {
                    if is_down {
                        Area {
                            x0: rule.at,
                            y0: rule.from,
                            x1: rule.at,
                            y1: rule.to,
                        }
                    } else {
                        Area {
                            x0: rule.from,
                            y0: rule.at,
                            x1: rule.to,
                            y1: rule.at,
                        }
                    }
                };
                let across = self.across.iter().map(|rule| of(rule, false));
                let down = self.down.iter().map(|rule| of(rule, true));
                // The ground of a page is no part of what is drawn on it.
                let most = self.width * self.height * 0.15;
                let fills = self.fills.iter().filter(|(own, color)| {
                    *color != 0xFF_FFFF && own.width() * own.height() < most
                });
                let fills = fills.map(|fill| fill.0);
                for part in across.chain(down).chain(fills) {
                    if part.touches(area, 1.0) {
                        *area = area.join(&part);
                    }
                }
                if *area == before {
                    break;
                }
            }
        }
        // Those that grew into one another are one.
        let mut whole: Vec<Area> = Vec::new();
        for mut area in groups {
            while let Some(at) = whole.iter().position(|other| other.touches(&area, -1.0)) {
                area = area.join(&whole.swap_remove(at));
            }
            whole.push(area);
        }
        // In a short file the words of a drawing can stay words.
        let groups: Vec<Area> = if self.is_short {
            let (own, rest): (Vec<Area>, Vec<Area>) =
                whole.into_iter().partition(|area| self.has_labels(area));
            charts.extend(own);
            rest
        } else {
            whole
        };
        let is_label = |piece: &mut Piece| {
            let own = piece.area();
            piece.letters.len() <= MAX_LABEL && charts.iter().any(|area| area.touches(&own, 4.0))
        };
        let mut labels: Vec<Piece> = self.pieces.extract_if(.., is_label).collect();
        self.turned.append(&mut labels);
        let all = || groups.iter().chain(&charts);
        let is_drawn = |x: f32, y: f32| all().any(|area| area.contains(x, y));
        let is_in = |x: f32, y: f32| groups.iter().any(|area| area.contains(x, y));
        self.across
            .retain(|rule| !is_drawn((rule.from + rule.to) / 2.0, rule.at));
        self.down
            .retain(|rule| !is_drawn(rule.at, (rule.from + rule.to) / 2.0));
        self.fills
            .retain(|(area, _)| !is_drawn((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0));
        // So is what is written in it.
        let mut words = 0;
        let text = &self.text;
        let mut is_out = |piece: &Piece| {
            let x = (piece.x0 + piece.x1) / 2.0;
            let (x, y) = turned(x, piece.y - piece.size * 0.3, -piece.turn);
            let is_drawn = is_in(x, y);
            if is_drawn {
                let letters = piece.letters.iter();
                let own = letters.map(|l| &text[l.text.start as usize..l.text.end as usize]);
                words += own.collect::<String>().split_whitespace().count();
            }
            !is_drawn
        };
        self.pieces.retain(&mut is_out);
        self.turned.retain(&mut is_out);
        self.drawn_words += words;
        pictures.retain(|picture| {
            let area = picture.area;
            !is_in((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0)
        });
        // A formula in a drawing is no picture of its own; the others keep
        // their numbers.
        for formula in self.formulas.iter_mut().filter(|own| !own.is_inset) {
            let area = &mut formula.area;
            if is_in((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0) {
                (area.x1, area.y1) = (area.x0, area.y0);
            }
        }
        let groups = groups.into_iter().map(|area| Shown {
            area,
            picture: None,
            text: String::new(),
            is_under: false,
            beside: Vec::new(),
            has_all: false,
        });
        pictures.extend(groups);
        let charts = charts.into_iter().map(|area| (area, true));
        let under = under.into_iter().map(|area| (area, false)).chain(charts);
        pictures.extend(under.map(|(area, has_all)| Shown {
            area,
            picture: None,
            text: String::new(),
            is_under: true,
            beside: Vec::new(),
            has_all,
        }));
        self.shown = pictures;
    }
}

/// Whether a square is as large as a box to tick.
fn is_tick_box(area: Area) -> bool {
    let (w, h) = (area.width(), area.height());
    (5.0..15.0).contains(&w) && (w - h).abs() < w * 0.12
}

/// Whether something is a line, whatever its ends look like.
fn is_thin(area: Area) -> bool {
    let (w, h) = (area.width(), area.height());
    w.min(h) <= MAX_RULE && w.max(h) >= 8.0 && w.max(h) > w.min(h) * 5.0
}

/// Whether a path is a line, as [`Sheet::add_path`] takes it, on a page of
/// `scale` pixels for a point.
pub fn is_line(cmds: &[PathCmd], scale: f32) -> bool {
    around(points(cmds)).is_some_and(|area| {
        is_thin(Area {
            x0: area.x0 / scale,
            y0: area.y0 / scale,
            x1: area.x1 / scale,
            y1: area.y1 / scale,
        })
    })
}

/// The lines in a thin path: dashes that lie close are one.
fn thin_parts(cmds: &[PathCmd], area: Area) -> Vec<Area> {
    let mut parts: Vec<Area> = Vec::new();
    let starts = |cmd: &PathCmd| matches!(cmd, PathCmd::MoveTo(_));
    let mut from = 0;
    while from < cmds.len() {
        let next = cmds[from + 1..].iter().position(starts);
        let to = next.map_or(cmds.len(), |next| from + 1 + next);
        parts.extend(around(points(&cmds[from..to])));
        from = to;
    }
    let is_across = area.width() > area.height();
    let ends = |own: &Area| {
        if is_across {
            (own.x0, own.x1)
        } else {
            (own.y0, own.y1)
        }
    };
    parts.sort_by(|a, b| ends(a).0.total_cmp(&ends(b).0));
    let mut out: Vec<Area> = Vec::new();
    for part in parts {
        match out.last_mut() {
            Some(last) if ends(&part).0 - ends(last).1 < 8.0 => *last = last.join(&part),
            _ => out.push(part),
        }
    }
    out
}

/// Whether something is as small as a bullet, and as wide as high.
fn is_dot(area: Area) -> bool {
    let (w, h) = (area.width(), area.height());
    (1.8..7.5).contains(&w) && (w - h).abs() < w * 0.15
}

/// The areas of a path that is several rectangles beside one another.
fn rectangles(cmds: &[PathCmd]) -> Option<Vec<Area>> {
    let parts = cmds.chunk_by(|_, next| !matches!(next, PathCmd::MoveTo(_)));
    let mut out: Vec<Area> = Vec::new();
    for part in parts {
        let area = around(points(part))?;
        // Four corners, and the first one again.
        let is_new = out.iter().all(|other| !other.touches(&area, -0.01));
        if part.len() > 6 || !is_new || out.len() > 1000 {
            return None;
        }
        out.push(area);
    }
    Some(out)
}

/// The inner edge of a rectangle that is drawn as the area between two.
fn frame_inside(cmds: &[PathCmd], outer: Area) -> Option<Area> {
    let mut parts = cmds.split_inclusive(|cmd| matches!(cmd, PathCmd::Close));
    let (a, b) = (parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (a, b) = (around(points(a))?, around(points(b))?);
    let inner = if a.width() < b.width() { a } else { b };
    let sides = [
        inner.x0 - outer.x0,
        inner.y0 - outer.y0,
        outer.x1 - inner.x1,
        outer.y1 - inner.y1,
    ];
    let is_thin = sides.iter().all(|side| (0.01..=MAX_RULE).contains(side));
    is_thin.then_some(inner)
}

fn points(cmds: &[PathCmd]) -> impl Iterator<Item = Point> + '_ {
    cmds.iter().flat_map(|cmd| match *cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => vec![p],
        PathCmd::QuadTo(a, p) => vec![a, p],
        PathCmd::CubicTo(a, b, p) => vec![a, b, p],
        PathCmd::Close => Vec::new(),
    })
}

fn around(points: impl Iterator<Item = Point>) -> Option<Area> {
    let areas = points.map(|p| Area {
        x0: p.x,
        y0: p.y,
        x1: p.x,
        y1: p.y,
    });
    areas.reduce(|a, b| a.join(&b)).filter(Area::is_finite)
}
