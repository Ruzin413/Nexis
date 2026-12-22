//! The text of a page in reading order, with a box for each letter: what
//! selecting, copying, finding and the AI chat work on.
//!
//! PDF files hold glyphs at places, in the order in which the program drew
//! them. Pieces on one line are put next to each other, and text in columns
//! is read column by column.

use std::ops::Range;

use ed_pdf_read::PageText;
use ed_render::{Point, Rect};

use super::file::Placement;

/// How far a line reaches above and below its baseline, by the font size.
const ABOVE: f32 = 0.92;
const BELOW: f32 = 0.26;
/// Lines looked at to find columns; more would be a page made to be slow.
const MAX_LINES: usize = 20_000;

/// A letter, or a cluster that is selected as one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    /// Where its text starts in the page's text.
    at: u32,
    x0: f32,
    x1: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    marks: Range<usize>,
    /// The part of the page's text, without the line break after it.
    text: Range<usize>,
    y0: f32,
    y1: f32,
}

/// The text of one page. Boxes are in points from the page's top left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub text: String,
    marks: Vec<Mark>,
    lines: Vec<Line>,
}

/// A glyph with its text, before the order is known.
struct Letter {
    text: Range<usize>,
    x0: f32,
    x1: f32,
}

/// Letters drawn next to each other on one line.
struct Piece {
    letters: Vec<Letter>,
    x0: f32,
    x1: f32,
    baseline: f32,
    size: f32,
    y0: f32,
    y1: f32,
    /// Not from left to right.
    turned: bool,
}

/// Whether `next` belongs to the same cluster as the text before it: vowel
/// signs and other marks, joiners, and a consonant after a virama.
fn joins(before: &str, next: char) -> bool {
    matches!(next,
        '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{093C}'
        | '\u{093E}'..='\u{094F}' | '\u{0951}'..='\u{0957}' | '\u{0962}' | '\u{0963}'
        | '\u{200C}' | '\u{200D}')
        || (before
            .trim_end_matches(['\u{200C}', '\u{200D}'])
            .ends_with('\u{094D}')
            && matches!(next, '\u{0904}'..='\u{0939}' | '\u{0958}'..='\u{0961}'))
}

impl Words {
    pub fn new(page: &PageText, place: &Placement) -> Words {
        let mut source = String::new();
        let pieces = pieces(page, place, &mut source);
        let mut words = Words::default();
        for line in reading_order(&pieces) {
            words.push_line(&line, &pieces, &source);
        }
        let end = words.lines.last().map_or(0, |line| line.text.end);
        words.text.truncate(end);
        words
    }

    fn push_line(&mut self, line: &[usize], pieces: &[Piece], source: &str) {
        let (first_mark, start) = (self.marks.len(), self.text.len());
        let (mut y0, mut y1) = (f32::MAX, f32::MIN);
        let mut end: Option<f32> = None;
        for &i in line {
            let piece = &pieces[i];
            if let Some(end) = end
                && self.text.len() > start
            {
                // A wide gap is one between columns of a table.
                let gap = if piece.x0 - end > piece.size * 1.5 {
                    '\t'
                } else {
                    ' '
                };
                let near = piece.x0 - end < piece.size * 0.15;
                if !(near || self.text.ends_with(char::is_whitespace)) {
                    self.text.push(gap);
                }
            }
            end = Some(piece.x1);
            (y0, y1) = (y0.min(piece.y0), y1.max(piece.y1));
            for letter in &piece.letters {
                let text = &source[letter.text.clone()];
                let known = &self.text[start..];
                let cluster = self.marks.len() > first_mark
                    && text.chars().next().is_none_or(|c| joins(known, c));
                match self.marks.last_mut() {
                    Some(mark) if cluster => {
                        mark.x0 = mark.x0.min(letter.x0);
                        mark.x1 = mark.x1.max(letter.x1);
                    }
                    _ => self.marks.push(Mark {
                        at: self.text.len() as u32,
                        x0: letter.x0,
                        x1: letter.x1,
                    }),
                }
                self.text.push_str(text);
            }
        }
        let keep = self.text[start..].trim_end().len();
        self.text.truncate(start + keep);
        while self.marks.len() > first_mark
            && self
                .marks
                .last()
                .is_some_and(|m| m.at as usize >= self.text.len())
        {
            self.marks.pop();
        }
        if keep == 0 {
            return;
        }
        self.lines.push(Line {
            marks: first_mark..self.marks.len(),
            text: start..self.text.len(),
            y0,
            y1,
        });
        self.text.push('\n');
    }

    fn mark_end(&self, line: &Line, mark: usize) -> usize {
        let next = (mark + 1 < line.marks.end).then(|| self.marks[mark + 1].at as usize);
        next.unwrap_or(line.text.end)
    }

    /// The place in the text nearest to a point.
    pub fn hit(&self, p: Point) -> usize {
        let away = |low: f32, high: f32, v: f32| (low - v).max(v - high).max(0.0);
        let distance = |line: &Line| {
            let marks = &self.marks[line.marks.clone()];
            let x0 = marks.iter().map(|m| m.x0).fold(f32::MAX, f32::min);
            let x1 = marks.iter().map(|m| m.x1).fold(f32::MIN, f32::max);
            // Up and down counts more: beside a line is still that line.
            away(line.y0, line.y1, p.y) * 4.0 + away(x0, x1, p.x)
        };
        let lines = self.lines.iter().map(|line| (distance(line), line));
        let Some((_, line)) = lines.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return 0;
        };
        for mark in &self.marks[line.marks.clone()] {
            if p.x < (mark.x0 + mark.x1) / 2.0 {
                return mark.at as usize;
            }
        }
        line.text.end
    }

    /// Whether there is text right at a point.
    pub fn over(&self, p: Point) -> bool {
        self.lines.iter().any(|line| {
            let marks = &self.marks[line.marks.clone()];
            (line.y0..line.y1).contains(&p.y)
                && marks
                    .iter()
                    .any(|m| (m.x0 - 2.0..m.x1 + 2.0).contains(&p.x))
        })
    }

    /// One box per line for a part of the text.
    pub fn rects(&self, range: Range<usize>) -> Vec<Rect> {
        let first = self
            .lines
            .partition_point(|line| line.text.end <= range.start);
        let lines = self.lines[first..].iter();
        let lines = lines.take_while(|line| line.text.start < range.end);
        lines
            .filter_map(|line| {
                let mut area: Option<(f32, f32)> = None;
                for i in line.marks.clone() {
                    let mark = self.marks[i];
                    if (mark.at as usize) < range.end && self.mark_end(line, i) > range.start {
                        let (x0, x1) = area.unwrap_or((mark.x0, mark.x1));
                        area = Some((x0.min(mark.x0), x1.max(mark.x1)));
                    }
                }
                let (x0, x1) = area?;
                Some(Rect::new(x0, line.y0, x1 - x0, line.y1 - line.y0))
            })
            .collect()
    }

    /// The word around a place, for a double click.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let part =
            |c: char| c.is_alphanumeric() || joins("", c) || matches!(c, '_' | '\'' | '\u{2019}');
        let at = self.floor(at);
        let right = self.text[at..].char_indices().find(|(_, c)| !part(*c));
        let end = right.map_or(self.text.len(), |(i, _)| at + i);
        let left = self.text[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| part(*c));
        let start = left.last().map_or(at, |(i, _)| i);
        if start < end {
            return start..end;
        }
        // Between words: the one letter there.
        let next = self.text[at..].chars().next().filter(|c| *c != '\n');
        at..at + next.map_or(0, char::len_utf8)
    }

    /// The line around a place, for a triple click.
    pub fn line_at(&self, at: usize) -> Range<usize> {
        let i = self.lines.partition_point(|line| line.text.end < at);
        self.lines.get(i).map_or(at..at, |line| line.text.clone())
    }

    fn floor(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// The text of a part, or all from its start on. Places from an older
    /// reading of the page may lie anywhere.
    pub fn slice(&self, from: usize, to: usize) -> &str {
        let (from, to) = (self.floor(from), self.floor(to));
        self.text.get(from..to).unwrap_or_default()
    }
}

/// Splits the glyphs where the line changes or a wide gap opens.
fn pieces(page: &PageText, place: &Placement, source: &mut String) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    // Where the last glyph ended and the way the line runs.
    let mut last: Option<(Point, Point, f32)> = None;
    for run in &page.runs {
        let size = (run.size as f32).clamp(0.5, 1e4);
        for glyph in &run.glyphs {
            let (start, end) = (place.point(glyph.start), place.point(glyph.end));
            if ![start.x, start.y, end.x, end.y]
                .iter()
                .all(|v| v.is_finite())
            {
                continue;
            }
            let (dx, dy) = (end.x - start.x, end.y - start.y);
            let length = dx.hypot(dy);
            let way = if length > 0.01 {
                Point::new(dx / length, dy / length)
            } else {
                last.map_or(Point::new(1.0, 0.0), |(_, way, _)| way)
            };
            let text = &run.text[glyph.text.clone()];
            // U+0000 and other controls that stand for nothing visible.
            let clean = text.chars().filter(|c| !c.is_control() && *c != '\u{AD}');
            let at = source.len();
            source.extend(clean);
            let text = at..source.len();
            let space = source[text.clone()].chars().all(char::is_whitespace);
            let turned = way.x < 0.97;

            let same = last.is_some_and(|(end, old, old_size)| {
                let size = size.max(old_size);
                let (x, y) = (start.x - end.x, start.y - end.y);
                let along = x * old.x + y * old.y;
                let across = (x * old.y - y * old.x).abs();
                let straight = old.x * way.x + old.y * way.y > 0.95;
                straight && across < size * 0.35 && (-size..size * 0.9).contains(&along)
            });
            if !same && space {
                // Alone it says nothing, not even where the next word starts.
                continue;
            }
            let up = Point::new(way.y, -way.x);
            let corner =
                |p: Point, k: f32| Point::new(p.x + up.x * k * size, p.y + up.y * k * size);
            let corners = [
                corner(start, ABOVE),
                corner(end, ABOVE),
                corner(start, -BELOW),
                corner(end, -BELOW),
            ];
            let low = |f: fn(&Point) -> f32| corners.iter().map(f).fold(f32::MAX, f32::min);
            let high = |f: fn(&Point) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max);
            let (x0, x1) = (low(|p| p.x), high(|p| p.x));
            let (y0, y1) = (low(|p| p.y), high(|p| p.y));
            if !same {
                pieces.push(Piece {
                    letters: Vec::new(),
                    x0,
                    x1,
                    baseline: start.y,
                    size,
                    y0,
                    y1,
                    turned,
                });
            }
            let Some(piece) = pieces.last_mut() else {
                continue;
            };
            // Words are often set apart by a move instead of a space.
            if let Some((end, _, _)) = last.filter(|_| same) {
                let gap = (start.x - end.x) * way.x + (start.y - end.y) * way.y;
                let known = piece
                    .letters
                    .last()
                    .is_some_and(|l| source[l.text.clone()].ends_with(char::is_whitespace));
                if gap > size * 0.2 && !known && !space {
                    let at = source.len();
                    source.push(' ');
                    piece.letters.push(Letter {
                        text: at..at + 1,
                        x0: piece.x1,
                        x1: x0,
                    });
                }
            }
            if !text.is_empty() || !piece.letters.is_empty() {
                piece.letters.push(Letter { text, x0, x1 });
            }
            piece.x0 = piece.x0.min(x0);
            piece.x1 = piece.x1.max(x1);
            piece.y0 = piece.y0.min(y0);
            piece.y1 = piece.y1.max(y1);
            piece.size = piece.size.max(size);
            last = Some((end, way, size));
        }
    }
    pieces.retain(|p| {
        let mut letters = p.letters.iter();
        letters.any(|l| !source[l.text.clone()].trim().is_empty())
    });
    pieces.iter_mut().for_each(|piece| in_order(piece, source));
    pieces
}

/// Some files give the vowel sign i as it is drawn, before its consonants.
/// Unicode has it after them.
fn in_order(piece: &mut Piece, source: &mut str) {
    const SIGN_I: &str = "\u{093F}";
    let consonant = |text: &str| {
        let c = text.chars().next();
        c.is_some_and(|c| matches!(c, '\u{0915}'..='\u{0939}' | '\u{0958}'..='\u{095F}'))
    };
    let texts: Vec<&str> = piece
        .letters
        .iter()
        .map(|l| &source[l.text.clone()])
        .collect();
    let first = |i: usize| {
        i == 0
            || !texts[i - 1].ends_with(|c: char| {
                consonant(c.encode_utf8(&mut [0; 4])) || matches!(c, '\u{093C}' | '\u{094D}')
            })
    };
    // Only where it cannot be right as it is: after no consonant.
    let wrong: Vec<usize> = (0..texts.len())
        .filter(|&i| texts[i] == SIGN_I && first(i))
        .filter(|&i| texts.get(i + 1).is_some_and(|t| consonant(t)))
        .collect();
    if wrong.is_empty() {
        return;
    }
    let mut moves = Vec::new();
    for i in wrong {
        let mut end = i + 2;
        while end < texts.len()
            && (texts[end].starts_with(['\u{094D}', '\u{093C}'])
                || texts[end - 1].ends_with('\u{094D}') && consonant(texts[end]))
        {
            end += 1;
        }
        moves.push((i, end));
    }
    for (from, to) in moves {
        piece.letters[from..to].rotate_left(1);
    }
}

/// The order in which to read the pieces: lines of indices.
fn reading_order(pieces: &[Piece]) -> Vec<Vec<usize>> {
    let mut upright: Vec<usize> = (0..pieces.len()).filter(|&i| !pieces[i].turned).collect();
    upright.sort_by(|&a, &b| pieces[a].baseline.total_cmp(&pieces[b].baseline));
    // Pieces on nearly one baseline are a line.
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for i in upright {
        let piece = &pieces[i];
        let fits = lines.last().is_some_and(|line| {
            let first = &pieces[line[0]];
            let near = first.size.min(piece.size) * 0.35;
            // Small raised or lowered text belongs to the line it touches.
            let reach = if first.size.max(piece.size) > first.size.min(piece.size) * 1.25 {
                first.size.max(piece.size) * 0.45
            } else {
                near
            };
            piece.baseline - first.baseline <= reach
        });
        match lines.last_mut().filter(|_| fits) {
            Some(line) => line.push(i),
            None => lines.push(vec![i]),
        }
    }
    for line in &mut lines {
        line.sort_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0));
    }
    let mut out = Vec::with_capacity(lines.len());
    if lines.len() <= MAX_LINES {
        by_columns(lines, pieces, &mut out, 0);
    } else {
        out = lines;
    }
    let turned = (0..pieces.len()).filter(|&i| pieces[i].turned);
    out.extend(turned.map(|i| vec![i]));
    out
}

/// Moves `lines` to `out`, columns of running text one after the other.
fn by_columns(lines: Vec<Vec<usize>>, pieces: &[Piece], out: &mut Vec<Vec<usize>>, depth: usize) {
    let mut from = 0;
    while from < lines.len() {
        let found = (depth < 8)
            .then(|| columns(&lines[from..], pieces))
            .flatten();
        let Some((count, gutter)) = found else {
            out.push(lines[from].clone());
            from += 1;
            continue;
        };
        let block = &lines[from..from + count];
        for left in [true, false] {
            let side = block.iter().map(|line| {
                let on = |i: &&usize| (pieces[**i].x0 < gutter) == left;
                line.iter().filter(on).copied().collect::<Vec<_>>()
            });
            let side: Vec<Vec<usize>> = side.filter(|line| !line.is_empty()).collect();
            by_columns(side, pieces, out, depth + 1);
        }
        from += count;
    }
}

/// Whether running text in columns starts at the first line: how many lines
/// it goes on for, and where the gap after the first column lies.
fn columns(lines: &[Vec<usize>], pieces: &[Piece]) -> Option<(usize, f32)> {
    let first = &lines[0];
    let size = pieces[first[0]].size;
    for pair in first.windows(2) {
        let (mut left, mut right) = (pieces[pair[0]].x1, pieces[pair[1]].x0);
        if right - left < size * 0.8 {
            continue;
        }
        let mut count = 0;
        let mut both = 0;
        // Letters, pieces, and the extent of the pieces on each side.
        let mut sides = [(0usize, 0usize, f32::MAX, f32::MIN, 0.0f32); 2];
        let mut last = pieces[first[0]].baseline;
        for line in lines {
            let baseline = pieces[line[0]].baseline;
            // A wide space ends the columns.
            if baseline - last > size * 6.0 {
                break;
            }
            let (mut l, mut r) = (left, right);
            let mut crosses = false;
            for &i in line {
                let p = &pieces[i];
                if p.x1 <= r - size * 0.4 && p.x0 < l {
                    l = l.max(p.x1);
                } else if p.x0 >= l + size * 0.4 {
                    r = r.min(p.x0);
                } else {
                    crosses = true;
                }
            }
            if crosses || r - l < size * 0.6 {
                break;
            }
            (left, right, last) = (l, r, baseline);
            let mut seen = [false; 2];
            for &i in line {
                let p = &pieces[i];
                let side = usize::from(p.x0 >= r);
                seen[side] = true;
                let s = &mut sides[side];
                *s = (
                    s.0 + p.letters.len(),
                    s.1 + 1,
                    s.2.min(p.x0),
                    s.3.max(p.x1),
                    s.4 + p.x1 - p.x0,
                );
            }
            count += 1;
            both += usize::from(seen[0] && seen[1]);
        }
        // Cells of a table are short, lines of text fill their column.
        let text = sides.iter().all(|(letters, parts, x0, x1, width)| {
            let parts = (*parts).max(1);
            letters / parts >= 15 && width / parts as f32 > (x1 - x0) * 0.55
        });
        if both >= 3 && text {
            return Some((count, (left + right) / 2.0));
        }
    }
    None
}

/// Text prepared for finding: small letters, single spaces, and the same
/// form for what looks the same. `places` has where each byte came from.
pub struct Folded {
    text: String,
    places: Vec<u32>,
}

impl Folded {
    pub fn new(text: &str) -> Folded {
        let mut out = Folded {
            text: String::with_capacity(text.len()),
            places: Vec::with_capacity(text.len()),
        };
        for (at, c) in text.char_indices() {
            match c {
                // Joiners change the look of a word, not the word.
                '\u{200B}'..='\u{200D}' | '\u{AD}' => {}
                c if c.is_whitespace() => {
                    if !out.text.ends_with(' ') {
                        out.push(' ', at);
                    }
                }
                '\u{FB00}'..='\u{FB04}' => {
                    let parts = ["ff", "fi", "fl", "ffi", "ffl"];
                    let part = parts[(c as u32 - 0xFB00) as usize];
                    part.chars().for_each(|c| out.push(c, at));
                }
                '\u{2018}' | '\u{2019}' => out.push('\'', at),
                '\u{201C}' | '\u{201D}' => out.push('"', at),
                '\u{0958}'..='\u{095F}' => {
                    let bases = ['क', 'ख', 'ग', 'ज', 'ड', 'ढ', 'फ', 'य'];
                    out.push(bases[(c as u32 - 0x0958) as usize], at);
                    out.push('\u{093C}', at);
                }
                c => c.to_lowercase().for_each(|c| out.push(c, at)),
            }
        }
        out.places.push(text.len() as u32);
        out
    }

    /// Bytes this takes.
    pub fn size(&self) -> usize {
        self.text.len() + self.places.len() * size_of::<u32>()
    }

    fn push(&mut self, c: char, at: usize) {
        self.text.push(c);
        self.places
            .extend(std::iter::repeat_n(at as u32, c.len_utf8()));
    }

    /// Where `needle` stands, as places in the text this was made from.
    pub fn find(&self, needle: &Folded) -> Vec<Range<usize>> {
        let wanted = needle.text.trim();
        if wanted.is_empty() {
            return Vec::new();
        }
        let found = self.text.match_indices(wanted);
        let found = found.map(|(at, part)| {
            // All of the last letter, even when only a part of it matched.
            let last = self.places[at + part.len() - 1];
            let end = self.places.partition_point(|place| *place <= last);
            let end = self.places.get(end).copied().unwrap_or(last);
            self.places[at] as usize..end as usize
        });
        found.collect()
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
